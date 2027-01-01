//! The leaguestones: where the three between Yhlgrym and Atzhaim stand, what
//! a camp by them is safe from, and who can read them.

mod common;
use common::FIRST_LEG;
use varif_core::character::Tongue;
use varif_core::leaguestones::Stands;
use varif_core::maps::HeightMap;
use varif_core::space::{map_cell_centre, CELLS_PER_MAP_CELL};
use varif_core::text::event_line;
use varif_core::world::OffRoad;
use varif_core::{
    chunk::is_water, leaguestone_book, load_world, parse_world_file, Command, CommandError,
    Distance, Event, Journey, LeaguestoneBook, MapCell, World, WorldCell, WorldGen, WorldMaps,
};

fn maps(height: &[u8]) -> WorldMaps {
    WorldMaps::from_parts(
        height,
        include_str!("../../../data/world/maps/height.ron"),
        include_bytes!("../../../data/world/maps/biome.png"),
        include_str!("../../../data/world/maps/biome.ron"),
        include_str!("../../../data/world/maps/biome_table.ron"),
    )
    .unwrap()
}

fn ground() -> WorldGen {
    let height = include_bytes!("../../../data/world/maps/height.png");
    WorldGen::new(7, &parse_world_file(FIRST_LEG).unwrap(), maps(height))
}

fn stone(gen: &WorldGen, key: &str) -> varif_core::StandingStone {
    let mut stones = gen.stones().iter();
    let stone = stones.find(|stone| stone.key.as_deref() == Some(key));
    stone.unwrap_or_else(|| panic!("no {key}")).clone()
}

fn apart(a: WorldCell, b: WorldCell) -> f64 {
    let (x, y) = (f64::from(a.x - b.x), f64::from(a.y - b.y));
    (x * x + y * y).sqrt()
}

/// On the road north, at its stone or anywhere else along it.
fn on_the_road(walked: Distance) -> World {
    let mut world = load_world(FIRST_LEG).unwrap();
    let (from, to) = (
        world.find_place("yhlgrym").unwrap(),
        world.find_place("atzhaim").unwrap(),
    );
    world.party_at = from;
    (world.party_site, world.party_pos) = (None, None);
    world.journey = Some(Journey {
        from,
        to,
        length: world.road_between(from, to).unwrap().length,
        walked,
        encounter_chance: 0,
        last_encounter_roll: None,
    });
    world
}

/// The same, standing on `cell` in open country.
fn off_the_road(cell: WorldCell) -> World {
    let mut world = on_the_road(Distance::from_walk_minutes(60));
    let left = world.journey.take().unwrap();
    world.off_road = Some(OffRoad {
        cell,
        stepped_off: None,
        left,
        carry: 0,
        last_encounter_roll: None,
    });
    world
}

#[test]
fn the_first_stone_stands_beside_the_road_halfway_to_the_fork() {
    let gen = ground();
    let track = gen.track("yhlgrym", "atzhaim").unwrap();
    let stone = stone(&gen, "yhlvyn");
    let along = track.nearest(stone.cell);
    let fork = track.nearest(map_cell_centre(MapCell::new(1251, 1133)));
    let share = along as f64 / fork as f64;
    assert!((0.45..0.55).contains(&share), "{share}");
    // Where the road runs at a slant, its line passes nearer than the cell
    // the stone faces.
    let gap = apart(stone.cell, track.cell_at(along));
    assert!((2.0..=6.1).contains(&gap), "{gap} cells off");
    assert!(apart(stone.faces, track.cell_at(along)) < 4.0);
    assert!(!gen.roads.is_road(stone.cell) && !is_water(stone.cell, &gen.maps));
}

/// Both stand where nothing round them is higher, once the height map has a
/// peak there.
#[test]
fn the_other_two_stand_on_their_peaks() {
    let gen = ground();
    for entry in &leaguestone_book().0 {
        let Stands::Peak { near, within } = entry.stands else {
            continue;
        };
        let cell = stone(&gen, &entry.key).cell;
        let reach = f64::from(within as i32 + 1) * f64::from(CELLS_PER_MAP_CELL);
        assert!(apart(cell, map_cell_centre(MapCell::new(near.0, near.1))) < reach);
        if leaguestone_book()
            .strayed(&gen.maps.height)
            .contains(&&*entry.key)
        {
            continue;
        }
        let height = |cell| gen.stamps.height(cell, &gen.maps);
        for (x, y) in [(1, 0), (-1, 0), (0, 1), (0, -1), (60, 60), (-60, 60)] {
            assert!(
                height(cell) >= height(cell.offset(x, y)),
                "{} {x} {y}",
                entry.key
            );
        }
    }
}

/// Nobody walks through one, nothing grows on it, and the ground beside it
/// is open.
#[test]
fn a_stone_is_in_the_way() {
    let gen = ground();
    for stone in gen.stones() {
        let chunk = gen.chunk(stone.cell.chunk());
        let (x, y) = stone.cell.in_chunk();
        assert!(chunk.blocked(x, y) && chunk.prop(x, y).is_none());
    }
}

/// Raising another peak in the height map moves the stone onto it.
#[test]
fn a_stone_follows_its_peak_when_the_land_is_sculpted() {
    let before = stone(&ground(), "summit").cell;
    let maps = maps(include_bytes!("../../../data/world/maps/height.png"));
    let peak = before.offset(-CELLS_PER_MAP_CELL, CELLS_PER_MAP_CELL / 2);
    let pixel = maps.height.grid.pixel_of(peak).unwrap();
    let (grid, sea, white) = (
        maps.height.grid,
        maps.height.sea_level,
        maps.height.white_metres,
    );
    let pixels = (0..grid.height).flat_map(|y| (0..grid.width).map(move |x| (x, y)));
    let grey = pixels.map(|at| {
        if at == pixel {
            u16::MAX
        } else {
            maps.height.grey(at.0, at.1)
        }
    });
    let height = HeightMap::new(grid, sea, white, grey.collect());
    let maps = WorldMaps { height, ..maps };
    let gen = WorldGen::new(7, &parse_world_file(FIRST_LEG).unwrap(), maps);
    let after = stone(&gen, "summit").cell;
    assert_eq!(gen.maps.height.grid.pixel_of(after), Some(pixel));
    assert!(!leaguestone_book()
        .strayed(&gen.maps.height)
        .contains(&"summit"));
}

/// Off the road, and on the peaks no road goes to, a camp near a stone is
/// warded too, once the world has been given the stones.
#[test]
fn a_camp_by_a_stone_is_warded_off_the_road() {
    let gen = ground();
    for stone in gen.stones() {
        let mut world = off_the_road(stone.cell.offset(3, 0));
        assert!(!world.at_leaguestone());
        world.set_stones(gen.stones());
        assert!(world.at_leaguestone());
        let mut far = off_the_road(stone.cell.offset(1300, 0));
        far.set_stones(gen.stones());
        assert!(!far.at_leaguestone(), "more than half a league off");
    }
}

/// Leaves only the player and Donold with sheets that know these tongues.
fn knowing(player: &[Tongue], donold: &[Tongue]) -> World {
    let mut world = on_the_road(Distance::from_leagues(6));
    let id = world.player_id().unwrap();
    for (index, person) in world.people.iter_mut().enumerate() {
        if let Some(sheet) = person.sheet.as_mut().filter(|_| person.in_party) {
            sheet.learning.clear();
            sheet.tongues = if index == id.index() { player } else { donold }.to_vec();
        }
    }
    world
}

fn read(world: &mut World, key: &str) -> (Event, String) {
    let minute = world.absolute_minute();
    let key = key.to_string();
    let mut events = world.apply(Command::ReadLeaguestone { key }).unwrap();
    assert_eq!(world.absolute_minute(), minute, "no time passes");
    let event = events.remove(0);
    let line = event_line(world, &event);
    (event, line)
}

#[test]
fn whoever_knows_the_tongue_reads_it() {
    let (_, line) = read(&mut knowing(&[Tongue::Yhlgori], &[]), "yhlvyn");
    assert!(line.contains("You read: \"Thus far I have come"), "{line}");

    // A companion reads what the player cannot.
    let mut world = knowing(&[Tongue::Aphlian], &[Tongue::Yhlgori]);
    let (event, line) = read(&mut world, "summit");
    let Event::LeaguestoneRead { readings, .. } = event else {
        panic!("{event:?}");
    };
    let reader = readings[0].reader.expect("a companion knows it");
    assert_ne!(Some(reader), world.player_id());
    assert!(
        line.contains(" reads aloud: \"Is this the hidden valley"),
        "{line}"
    );

    // The words are there to see even when nobody knows them.
    let (_, line) = read(&mut knowing(&[], &[]), "first-peak");
    assert!(line.contains("Kerel un loukoztxui") && line.contains("Nobody here can read it"));
    assert!(!line.contains("conqueror"), "{line}");

    // Whoever is fluent in Shentz makes out the old.
    let (_, line) = read(&mut knowing(&[Tongue::Shentz], &[]), "first-peak");
    assert!(line.contains("You read: \"When the conqueror"), "{line}");

    let nothing = Command::ReadLeaguestone { key: "?".into() };
    let refused = knowing(&[], &[]).apply(nothing);
    assert_eq!(refused, Err(CommandError::NothingToRead));
}

/// A save keeps where the stones stood; loading it moves them to today's.
#[test]
fn an_old_save_takes_todays_stones() {
    let today = load_world(FIRST_LEG).unwrap();
    let mut saved = today.clone();
    saved.leaguestones[0].at = Distance::from_leagues(8);
    saved.take_leaguestones_of(&today);
    assert_eq!(saved.leaguestones, today.leaguestones);
}

#[test]
fn the_book_says_what_is_wrong_with_it() {
    let file = parse_world_file(FIRST_LEG).unwrap();
    assert_eq!(leaguestone_book().problems(&file), Vec::<String>::new());
    let line = "lines: [(tongue: Shentz, meaning: \"m\")]";
    let entry = |stands: &str| format!("(key: \"a\", stands: {stands}, {line})");
    let road = entry("Road(\"yhlgrym\", \"nowhere\")");
    let book = LeaguestoneBook::parse(&format!("[{road}]")).unwrap();
    assert_eq!(book.problems(&file).len(), 1);
    for wrong in [
        format!("[{road}, {road}]"),
        format!("[{}]", entry("Peak(near: (9000, 1), within: 3)")),
        format!("[{}]", entry("Peak(near: (900, 900), within: 0)")),
        "[(key: \"a\", stands: Road(\"a\", \"b\"), lines: [])]".to_string(),
    ] {
        assert!(LeaguestoneBook::parse(&wrong).is_err(), "{wrong}");
    }
}
