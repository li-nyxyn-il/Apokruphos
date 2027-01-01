//! Scatter (C2 step 32): props placed on the generated ground by a biome
//! rule table, seeded, in groves and drifts, never on a road, stamp or site.

mod common;
use common::FIRST_LEG;
use std::collections::BTreeMap;
use varif_core::chunk::BLOCKED;
use varif_core::{
    generate_chunk_stamped, generate_world_chunk, parse_world_file, BiomeTable, ChunkCoord, Ground,
    RoadNet, ScatterTable, Stamps, WorldCell, WorldGen, WorldMaps, APRON, CHUNK_SIZE, ROAD, STAMP,
    WATER,
};

const TABLE: &str = include_str!("../../../data/world/maps/biome_table.ron");
const SCATTER: &str = include_str!("../../../data/world/maps/scatter.ron");

fn placeholder_maps() -> WorldMaps {
    WorldMaps::from_parts(
        include_bytes!("../../../data/world/maps/height.png"),
        include_str!("../../../data/world/maps/height.ron"),
        include_bytes!("../../../data/world/maps/biome.png"),
        include_str!("../../../data/world/maps/biome.ron"),
        TABLE,
    )
    .unwrap()
}

fn table() -> ScatterTable {
    ScatterTable::from_text(SCATTER, &BiomeTable::from_text(TABLE).unwrap()).unwrap()
}

/// The chunks round each slice town (footprint, apron and a ring more),
/// and chunks every so often along each slice road.
fn sample_chunks(stamps: &Stamps, roads: &RoadNet) -> Vec<ChunkCoord> {
    let mut coords = Vec::new();
    for stamp in &stamps.stamps {
        let (lo, hi) = stamp.reserved_bounds();
        let (a, b) = (lo.offset(-40, -40).chunk(), hi.offset(40, 40).chunk());
        for y in a.y..=b.y {
            for x in a.x..=b.x {
                coords.push(ChunkCoord::new(x, y));
            }
        }
    }
    for line in &roads.lines {
        for (i, cell) in line.cells().into_iter().enumerate() {
            if i % 4000 == 0 {
                let c = cell.chunk();
                coords.push(c);
                coords.push(ChunkCoord::new(c.x + 1, c.y));
            }
        }
    }
    coords.sort();
    coords.dedup();
    coords
}

/// The real table reads, covers every biome, and works out its keep
/// chances; a broken table is refused with the reason.
#[test]
fn the_table_reads_and_refuses_what_it_should() {
    let biomes = BiomeTable::from_text(TABLE).unwrap();
    let t = table();
    assert!(t.props[t.find("boulder").unwrap()].blocks);
    assert!(!t.props[t.find("tufts").unwrap()].blocks);
    let gorge = biomes.find("yhlvyn_gorge").unwrap();
    assert!(!t.rules[gorge].is_empty());
    for rule in t.rules.iter().flatten() {
        // A tile holds about one prop: spacing squared times the keep chance
        // is the density.
        let s = rule.spacing as u32;
        assert!(rule.keep <= 1000);
        match rule.per_thousand {
            // A rule that gives its tiles' side fills every tile.
            0 => assert_eq!(rule.keep, 1000),
            density => assert_eq!(rule.keep, (density * s * s).min(1000)),
        }
    }
    // The real file has a rule list for every biome of the biome table, and
    // the slice's biomes are not bare.
    assert_eq!(t.rules.len(), biomes.biomes.len());
    for key in ["shentzlia", "yhlvyn_gorge", "maphlia_piedmont"] {
        assert!(!t.rules[biomes.find(key).unwrap()].is_empty(), "{key}");
    }
    let refused = [
        (
            r#"(props: [], biomes: [(biome: "nowhere", scatter: [])])"#,
            "nowhere",
        ),
        (
            r#"(props: [], biomes: [(biome: "shentzlia", scatter: [(prop: "rock", per_thousand: 3)])])"#,
            "rock",
        ),
        (
            r#"(props: [(key: "a", name: "A", blocks: true)], biomes: [(biome: "shentzlia", scatter: [(prop: "a", per_thousand: 0)])])"#,
            "1 to 1000",
        ),
        (
            r#"(props: [(key: "a", name: "A", blocks: true)], biomes: [(biome: "shentzlia", scatter: [(prop: "a", per_thousand: 3, every_cells: 90)])])"#,
            "give one of them",
        ),
        (
            r#"(props: [], biomes: [(biome: "shentzlia", scatter: []), (biome: "shentzlia", scatter: [])])"#,
            "twice",
        ),
        (
            r#"(props: [(key: "a", name: "A", blocks: true), (key: "a", name: "B", blocks: false)], biomes: [])"#,
            "two props",
        ),
        (
            r#"(props: [(key: "a", name: "A", blocks: true)], biomes: [(biome: "shentzlia", scatter: [(prop: "a", per_thousand: 3, from_metres: 900, below_metres: 900)])])"#,
            "empty height band",
        ),
        (
            r#"(props: [(key: "a", name: "A", blocks: true)], biomes: [(biome: "shentzlia", scatter: [(prop: "a", per_thousand: 3, patches: [(field: 1, cells: 40, from: 60, to: 60)])])])"#,
            "a patch of 40 cells from 60 to 60",
        ),
        (
            r#"(props: [(key: "a", name: "A", blocks: true)], biomes: [(biome: "shentzlia", scatter: [(prop: "a", per_thousand: 3, patches: [(field: 1, cells: 40), (field: 2, cells: 40), (field: 3, cells: 40)])])])"#,
            "3 patches",
        ),
    ];
    for (text, names) in refused {
        let error = ScatterTable::from_text(text, &biomes)
            .unwrap_err()
            .to_string();
        assert!(error.contains(names), "{names}: {error}");
    }
}

const TREES: [&str; 11] = [
    "koniphyr",
    "willow_branch_pine",
    "bahklia",
    "merrywood",
    "skhok",
    "ebynwood",
    "oak",
    "maple",
    "southern_pine",
    "laezyryn",
    "pine",
];

/// Each biome grows its canon plants (Flora 6.1, with the rulings of 21 Dec
/// 2026) and a biome with none grows none. Trees block, flowers do not.
#[test]
fn each_biome_grows_its_canon_plants() {
    let biomes = BiomeTable::from_text(TABLE).unwrap();
    let t = table();
    let grown = |biome: &str| -> Vec<&str> {
        t.rules[biomes.find(biome).unwrap()]
            .iter()
            .map(|r| t.props[r.prop].key.as_str())
            .collect()
    };
    let canon: [(&str, &[&str]); 9] = [
        (
            "shentzlia",
            &["saltbush", "bahklia", "koniphyr", "willow_branch_pine"],
        ),
        (
            "upper_shentz",
            &["sage", "redweed", "koniphyr", "willow_branch_pine"],
        ),
        ("yhlvyn_gorge", &["merrywood", "skhok", "koniphyr_flower"]),
        // The manuscript's spring scene (Casimir, 31 Dec 2026), under slopes
        // that have the mountains' conifers.
        (
            "yhlgrym_valley",
            &[
                "merrywood",
                "skhok",
                "koniphyr",
                "willow_branch_pine",
                "koniphyr_flower",
            ],
        ),
        // The mountains are full of trees (Casimir, 30 Dec 2026).
        ("shentz_ptormia_belt", &["koniphyr", "willow_branch_pine"]),
        (
            "maphlia_piedmont",
            &["ebynwood", "merrywood", "niaphyr", "zeiphyr"],
        ),
        ("greenwood", &["merrywood", "oak", "maple", "southern_pine"]),
        (
            "ptormyk_valley",
            &["yellow_grass", "laezyryn", "pine", "bleja"],
        ),
        ("vin_vonelhyl", &["pine"]),
    ];
    for (biome, plants) in canon {
        let grown = grown(biome);
        for plant in plants {
            assert!(grown.contains(plant), "{plant} in {biome}");
        }
        for tree in TREES {
            assert_eq!(
                grown.contains(&tree),
                plants.contains(&tree),
                "{tree} in {biome}"
            );
        }
    }
    for bare in ["koloudian_desert", "yhlmahn", "kamlor"] {
        assert_eq!(grown(bare), Vec::<&str>::new(), "{bare}");
    }
    // Everywhere else has springs, and Aphlora nothing more.
    assert_eq!(grown("aphlora_lowlands"), ["spring"]);
    for (biome, _) in canon {
        assert!(grown(biome).contains(&"spring"), "{biome}");
    }
    for tree in TREES {
        assert!(t.props[t.find(tree).unwrap()].blocks, "{tree} blocks");
    }
    for flower in ["niaphyr", "zeiphyr", "koniphyr_flower"] {
        assert!(!t.props[t.find(flower).unwrap()].blocks, "{flower}");
    }
}

/// Shentzlia is one biome in height bands: bahklia on the valley floor, forest
/// where the ground climbs to the mountains, and no grass on the hyls.
#[test]
fn shentzlia_grows_different_plants_as_the_ground_rises() {
    let shentzlia = BiomeTable::from_text(TABLE).unwrap().find("shentzlia");
    let t = table();
    let found = |metres: i32| -> BTreeMap<&str, u32> {
        let mut found = BTreeMap::new();
        // Wide enough to have many groves and clearings in it.
        for y in 0..1200 {
            for x in 0..1200 {
                if let Some(p) = t.prop_at(9, WorldCell::new(x, y), shentzlia, None, metres) {
                    *found.entry(t.props[p].key.as_str()).or_insert(0) += 1;
                }
            }
        }
        found
    };
    let (floor, conifers, hyl) = (found(950), found(1400), found(1700));
    assert!(floor.contains_key("bahklia") && floor.contains_key("saltbush"));
    assert!(!floor.contains_key("willow_branch_pine"));
    assert!(!conifers.contains_key("bahklia") && !conifers.contains_key("saltbush"));
    assert!(conifers["koniphyr"] > 4 * floor["koniphyr"]);
    assert!(conifers.contains_key("willow_branch_pine"));
    for plant in ["bahklia", "tufts", "dry_grass", "saltbush"] {
        assert!(!hyl.contains_key(plant), "{plant} on the hyls");
    }
    assert!(hyl.contains_key("koniphyr") && hyl.contains_key("willow_branch_pine"));
    assert!(hyl.contains_key("small_bush") && hyl.contains_key("boulder"));
}

/// Upper Shentz is wooded up to a treeline: conifers on its lower slopes,
/// fewer near the line, and none above it.
#[test]
fn the_conifers_of_upper_shentz_stop_at_the_treeline() {
    let upper = BiomeTable::from_text(TABLE).unwrap().find("upper_shentz");
    let t = table();
    let trees = |metres: i32| {
        (0..800 * 800)
            .filter_map(|i| {
                let cell = WorldCell::new(i % 800, i / 800);
                t.prop_at(9, cell, upper, None, metres)
            })
            .filter(|&prop| TREES.contains(&t.props[prop].key.as_str()))
            .count()
    };
    let (slopes, near, above) = (trees(2500), trees(3600), trees(4000));
    assert!(slopes > 2 * near && near > 0, "{slopes} and {near}");
    assert_eq!(above, 0);
}

#[test]
fn no_prop_lands_on_a_road_stamp_site_or_water_cell() {
    let maps = placeholder_maps();
    let file = parse_world_file(FIRST_LEG).unwrap();
    let roads = RoadNet::of(&file);
    let t = table();
    for seed in [0, 192] {
        let stamps = Stamps::of(seed, &file, &maps);
        let mut placed = 0;
        for coord in sample_chunks(&stamps, &roads) {
            let chunk = generate_world_chunk(coord, &maps, &roads, &stamps, &t);
            for y in 0..CHUNK_SIZE as u32 {
                for x in 0..CHUNK_SIZE as u32 {
                    let Some(prop) = chunk.prop(x, y) else {
                        continue;
                    };
                    placed += 1;
                    let flags = chunk.flags(x, y);
                    assert_eq!(flags & (ROAD | STAMP | WATER), 0, "{coord:?} ({x}, {y})");
                    let cell = coord.cell(x, y);
                    assert!(!stamps.reserved(cell));
                    for stamp in &stamps.stamps {
                        assert!(stamp.distance(cell) > APRON);
                    }
                    assert_eq!(flags & BLOCKED != 0, t.props[prop].blocks);
                }
            }
        }
        assert!(placed > 1000, "seed {seed}: only {placed} props");
    }
}

#[test]
fn the_same_seed_gives_the_same_props_and_another_seed_others() {
    let maps = placeholder_maps();
    let file = parse_world_file(FIRST_LEG).unwrap();
    let roads = RoadNet::of(&file);
    let t = table();
    let stamps = Stamps::of(192, &file, &maps);
    // Only chunks that grow props can show that another seed changes them.
    // Yhlmahn and Kamlor have none, and Sthepenhall now stands in Yhlmahn.
    let coords: Vec<ChunkCoord> = sample_chunks(&stamps, &roads)
        .into_iter()
        .filter(|&c| {
            maps.biome_at(c.cell(0, 0)).is_some() && {
                let chunk = generate_world_chunk(c, &maps, &roads, &stamps, &t);
                (0..CHUNK_SIZE as u32)
                    .any(|y| (0..CHUNK_SIZE as u32).any(|x| chunk.prop(x, y).is_some()))
            }
        })
        .take(40)
        .collect();
    assert!(coords.len() >= 5, "only {} chunks with props", coords.len());
    let digests = |stamps: &Stamps| -> Vec<u64> {
        coords
            .iter()
            .map(|&c| generate_world_chunk(c, &maps, &roads, stamps, &t).props_digest())
            .collect()
    };
    assert_eq!(digests(&stamps), digests(&Stamps::of(192, &file, &maps)));
    assert_ne!(digests(&stamps), digests(&Stamps::of(193, &file, &maps)));
}

#[test]
fn scatter_changes_nothing_but_props_and_blocked_cells() {
    let maps = placeholder_maps();
    let file = parse_world_file(FIRST_LEG).unwrap();
    let roads = RoadNet::of(&file);
    let stamps = Stamps::of(7, &file, &maps);
    let t = table();
    for coord in sample_chunks(&stamps, &roads).into_iter().take(60) {
        let bare = generate_chunk_stamped(coord, &maps, &roads, &stamps);
        let full = generate_world_chunk(coord, &maps, &roads, &stamps, &t);
        for y in 0..CHUNK_SIZE as u32 {
            for x in 0..CHUNK_SIZE as u32 {
                assert_eq!(bare.height(x, y), full.height(x, y));
                assert_eq!(bare.biome(x, y), full.biome(x, y));
                let (b, f) = (bare.flags(x, y), full.flags(x, y));
                assert_eq!(b & !BLOCKED, f & !BLOCKED);
                if b & BLOCKED != 0 {
                    assert_ne!(f & BLOCKED, 0);
                }
                if f & BLOCKED != b & BLOCKED {
                    assert!(full.prop(x, y).is_some(), "only a prop adds a block");
                }
            }
        }
    }
}

/// Rules held to patches grow in groves: the patches hold their share of the
/// ground, a rule has its whole density inside them and nothing outside, and
/// two rules that share a field and size share their groves.
#[test]
fn patches_hold_their_share_and_gather_what_grows_into_groves() {
    use varif_core::ScatterPatch;
    let grove = |from, to| ScatterPatch {
        field: 1,
        cells: 50,
        from,
        to,
    };
    let across = 1500;
    let cells = || (0..across * across).map(|i| WorldCell::new(i % across - 700, i / across - 700));
    for (from, to) in [(0, 25), (80, 100), (60, 80), (0, 100)] {
        let held = cells().filter(|&c| grove(from, to).holds(5, c)).count();
        let share = held as f64 * 100.0 / f64::from(across * across);
        let wanted = f64::from(to - from);
        assert!((share - wanted).abs() < 4.0, "{share} for {from} to {to}");
    }
    let biomes = BiomeTable::from_text(TABLE).unwrap();
    let text = r#"(props: [(key: "a", name: "A", blocks: true), (key: "b", name: "B", blocks: true)],
        biomes: [(biome: "shentzlia", scatter: [
            (prop: "a", per_thousand: 40, patches: [(field: 1, cells: 50, from: 80)]),
            (prop: "b", per_thousand: 40, patches: [(field: 1, cells: 50, from: 80)]),
        ])])"#;
    let t = ScatterTable::from_text(text, &biomes).unwrap();
    let mut found = [0u32; 2];
    for cell in cells() {
        if let Some(prop) = t.prop_at(5, cell, biomes.find("shentzlia"), None, 0) {
            assert!(grove(80, 100).holds(5, cell));
            found[prop] += 1;
        }
    }
    let wanted = 40.0 / 1000.0 * 0.2 * f64::from(across * across);
    for found in found {
        assert!((f64::from(found) / wanted - 1.0).abs() < 0.25, "{found}");
    }
}

#[test]
fn props_of_one_rule_are_evenly_spaced_and_near_their_density() {
    let maps = placeholder_maps();
    let t = table();
    let biomes = BiomeTable::from_text(TABLE).unwrap();
    // Upper Shentz is on the temporary biome map, and each of its
    // scatter rules names a different prop. Shentzlia's koniphyr rules
    // share a prop across height bands, so they cannot be counted apart
    // with one metres value.
    let upper = biomes.find("upper_shentz").unwrap();
    let file = parse_world_file(FIRST_LEG).unwrap();
    let line = RoadNet::of(&file)
        .line("atzchhelm-ivhaan", "drazihaim")
        .unwrap()
        .clone();
    let deep = |c: WorldCell| {
        [(-64, -64), (63, -64), (-64, 63), (63, 63), (0, 0)]
            .iter()
            .all(|&(dx, dy)| maps.biome_at(c.offset(dx, dy)) == Some("upper_shentz"))
    };
    let high = line
        .cells()
        .into_iter()
        .step_by(97)
        .find(|&c| deep(c))
        .expect("the road climbs through Upper Shentz");
    let mut by_prop: BTreeMap<usize, Vec<WorldCell>> = BTreeMap::new();
    let mut upper_cells = 0u32;
    for dy in -64..64 {
        for dx in -64..64 {
            let cell = high.offset(dx, dy);
            let biome = varif_core::biome_of(3, cell, &maps);
            if biome == Some(upper) {
                upper_cells += 1;
            }
            if let Some(p) = t.prop_at(3, cell, biome, None, 0) {
                if biome == Some(upper) {
                    by_prop.entry(p).or_default().push(cell);
                }
            }
        }
    }
    assert!(
        upper_cells > 4000,
        "the patch is mostly Upper Shentz: {upper_cells}"
    );
    let even = |rule: &&varif_core::ScatterRule| rule.patches.iter().all(Option::is_none);
    for rule in t.rules[upper].iter().filter(even) {
        let cells = by_prop.get(&rule.prop).cloned().unwrap_or_default();
        // Evenly spaced: no two props of one rule closer than a third of a
        // tile, counting a diagonal as one (later rules can lose a cell to
        // earlier ones, never gain one).
        let gap = rule.spacing / 3;
        for (i, a) in cells.iter().enumerate() {
            for b in &cells[i + 1..] {
                let d = (a.x - b.x).abs().max((a.y - b.y).abs());
                assert!(d > gap, "{} too close: {a:?} {b:?}", t.props[rule.prop].key);
            }
        }
        // Near the density: within half to one and a half times.
        let expected = rule.per_thousand * upper_cells / 1000;
        let got = cells.len() as u32;
        assert!(
            got * 2 >= expected && got * 2 <= expected * 3 + 4,
            "{}: {got} against about {expected}",
            t.props[rule.prop].key
        );
    }
}

#[test]
fn chunks_agree_on_props_along_their_borders() {
    let maps = placeholder_maps();
    let file = parse_world_file(FIRST_LEG).unwrap();
    let roads = RoadNet::of(&file);
    let stamps = Stamps::of(1, &file, &maps);
    let t = table();
    // Every prop is worked out from its world cell alone: the chunk that
    // holds a cell gives it the prop the table gives that cell.
    let coords: Vec<ChunkCoord> = sample_chunks(&stamps, &roads)
        .into_iter()
        .take(20)
        .collect();
    for coord in coords {
        let chunk = generate_world_chunk(coord, &maps, &roads, &stamps, &t);
        for y in 0..CHUNK_SIZE as u32 {
            for x in 0..CHUNK_SIZE as u32 {
                let cell = coord.cell(x, y);
                let flags = chunk.flags(x, y);
                let free = flags & (ROAD | WATER) == 0 && !stamps.reserved(cell);
                let want = if free {
                    t.prop_at(
                        1,
                        cell,
                        chunk.biome(x, y),
                        None,
                        i32::from(chunk.height(x, y)),
                    )
                } else {
                    None
                };
                assert_eq!(chunk.prop(x, y), want);
            }
        }
    }
}

#[test]
fn the_towns_still_reach_their_roads_with_props_on_the_ground() {
    let maps = placeholder_maps();
    let file = parse_world_file(FIRST_LEG).unwrap();
    let roads = RoadNet::of(&file);
    let stamps = Stamps::of(192, &file, &maps);
    let t = table();
    let mut ground = Ground::new(&maps, &roads, &stamps).with_scatter(&t);
    for stamp in &stamps.stamps {
        let other = if stamp.place == "yhlgrym" {
            "atzhaim"
        } else {
            "falls"
        };
        let (_, exit) = varif_core::gate_exit(&file, &stamp.place, other).unwrap();
        let (lo, hi) = stamp.reserved_bounds();
        let reached = ground.reach(&stamp.gate_cells(), (lo.offset(-2, -2), hi.offset(2, 2)));
        for &cell in stamp.sites.values() {
            assert!(reached.contains(&stamp.world_cell(cell)));
        }
        assert!(reached.contains(&exit));
    }
}

/// The trees found without generating the ground are the ones the ground has,
/// on the same cells at the same heights, whatever square is asked about.
#[test]
fn trees_found_from_afar_are_the_ones_that_stand_there() {
    let file = parse_world_file(FIRST_LEG).unwrap();
    let gen = WorldGen::new(192, &file, placeholder_maps()).with_scatter(table());
    let props = &gen.scatter.as_ref().unwrap().props;
    let wanted = |prop: usize| props[prop].blocks;
    let mut found = 0;
    for coord in sample_chunks(&gen.stamps, &gen.roads) {
        let chunk = gen.chunk(coord);
        let mut there = Vec::new();
        for y in 0..CHUNK_SIZE as u32 {
            for x in 0..CHUNK_SIZE as u32 {
                if let Some(prop) = chunk.prop(x, y).filter(|&prop| wanted(prop)) {
                    there.push((coord.cell(x, y), prop, chunk.height(x, y)));
                }
            }
        }
        there.sort();
        let lo = coord.origin();
        let hi = lo.offset(CHUNK_SIZE, CHUNK_SIZE);
        assert_eq!(gen.props_between(lo, hi, wanted), there, "{coord:?}");
        // A square across the chunks' borders has the same ones in it.
        let across = gen.props_between(lo.offset(-5, -5), hi.offset(5, 5), wanted);
        let inside = |cell: WorldCell| cell.chunk() == coord;
        let inside: Vec<_> = across.into_iter().filter(|p| inside(p.0)).collect();
        assert_eq!(inside, there, "{coord:?}");
        found += there.len();
    }
    assert!(found > 1000, "only {found} props");
}
