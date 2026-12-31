//! Town movement: the party's position on a town grid, paths across it, and
//! walks that spend game time.

mod common;
use common::FIRST_LEG;
use varif_core::{
    load_world, parse_world_file, time_on_foot, world_file_text, AdvanceKind, CellPos, Command,
    CommandError, Event, GameMinutes, PersonId, TimeMode, TownGrid, World, WALK_CELLS_PER_MINUTE,
};

fn first_leg() -> World {
    load_world(FIRST_LEG).unwrap()
}

/// Sthepenhall laid out as one long street, so walks take several minutes.
/// Cells 0 to 118 are open, 119 is blocked and 120 is open but cut off.
fn street() -> World {
    let mut file = parse_world_file(FIRST_LEG).unwrap();
    let grid = file
        .towns
        .iter_mut()
        .find(|t| t.place == "sthepenhall")
        .unwrap();
    let width = 121;
    grid.height = vec!["0".repeat(width)];
    grid.walkable = vec![format!("{}#.", ".".repeat(width - 2))];
    grid.ramp = vec![".".repeat(width)];
    grid.sites = [
        ("gate", 0),
        ("north-gate", 0),
        ("inn", 10),
        ("market", 20),
        ("forum", 30),
        ("dock", 50),
        ("stables", 40),
        ("river-road", 60),
        ("palace", 100),
    ]
    .into_iter()
    .map(|(key, x)| (key.to_string(), (x, 0)))
    .collect();
    load_world(&world_file_text(&file)).unwrap()
}

fn site(world: &World, key: &str) -> varif_core::SiteId {
    world.place(world.party_at).unwrap().find_site(key).unwrap()
}

/// Minutes since midnight.
fn clock(world: &World) -> u32 {
    world.hour * 60 + world.minute
}

fn open_grid(height: &[&str]) -> TownGrid {
    TownGrid {
        place: "test".to_string(),
        origin: (0, 0),
        height: height.iter().map(|r| r.to_string()).collect(),
        walkable: height.iter().map(|r| ".".repeat(r.len())).collect(),
        ramp: height.iter().map(|r| ".".repeat(r.len())).collect(),
        sites: Default::default(),
        notes: String::new(),
        buildings: Default::default(),
        stamp: Default::default(),
        base: 0,
        cliff: None,
    }
}

/// Paths across a town grid: through joined cells, around a cliff, the
/// shortest way and the same every time, and none to a cut-off cell.
#[test]
fn a_path_is_the_shortest_walk_through_joined_cells() {
    let line = open_grid(&["00000"]);
    // The middle column stands two steps up, a cliff on both sides.
    let cliff = open_grid(&["020", "020", "000"]);
    let square = open_grid(&["0000", "0000", "0000", "0000"]);
    let mut walled = open_grid(&["030", "000"]);
    walled.walkable = vec!["...".to_string(), "#.#".to_string()];
    let cases = [
        (
            "end to end",
            &line,
            (0, 0),
            (4, 0),
            Some(vec![(0, 0), (1, 0), (2, 0), (3, 0), (4, 0)]),
        ),
        (
            "to where you stand",
            &line,
            (2, 0),
            (2, 0),
            Some(vec![(2, 0)]),
        ),
        (
            "around a cliff",
            &cliff,
            (0, 0),
            (2, 0),
            Some(vec![(0, 0), (0, 1), (0, 2), (1, 2), (2, 2), (2, 1), (2, 0)]),
        ),
        ("to a cut-off cell", &walled, (0, 0), (1, 1), None),
        ("off the grid", &line, (0, 0), (5, 5), None),
    ];
    for (name, grid, from, to, expected) in cases {
        let path = grid.path(from, to);
        assert_eq!(path, expected, "{name}");
        for pair in path.iter().flat_map(|p| p.windows(2)) {
            assert!(grid.connects(pair[0], pair[1]), "{name}");
        }
    }

    let first = square.path((0, 0), (3, 3)).unwrap();
    assert_eq!(first.len(), 7, "six steps across an open square");
    for _ in 0..10 {
        assert_eq!(square.path((0, 0), (3, 3)).unwrap(), first);
    }
}

#[test]
fn the_party_starts_on_the_gate_cell_of_sthepenhall() {
    let world = first_leg();
    let grid = world.place(world.party_at).unwrap().grid.as_ref().unwrap();
    let gate = grid.site_cell("gate").unwrap();
    assert_eq!(world.party_pos, Some(CellPos::at_cell(gate)));
    assert_eq!(world.party_cell(), Some(gate));
    // A cell position counts sixteenths of a cell.
    let pos = CellPos::at_cell((3, 2));
    assert_eq!((pos.x, pos.y), (48, 32));
    assert_eq!(pos.cell(), (3, 2));
}

#[test]
fn a_turn_based_walk_spends_exactly_its_minutes() {
    let mut world = street();
    let palace = site(&world, "palace");
    let gate = site(&world, "gate");
    let start = clock(&world);
    let at = world.party_at;

    let events = world.apply(Command::Walk { to: palace }).unwrap();

    // 100 steps at 40 a minute is three minutes, rounded up.
    assert_eq!(WALK_CELLS_PER_MINUTE, 40);
    assert_eq!(clock(&world) - start, 3);
    assert_eq!(world.party_cell(), Some((100, 0)));
    assert_eq!(world.party_site, Some(palace));
    assert_eq!(
        events,
        [Event::Walked {
            at,
            from: Some(gate),
            to: palace,
            on: world.date,
        }]
    );
    assert!(world.town_walk.is_none());
}

#[test]
fn moving_to_a_cell_reaches_it_and_a_site_cell_stands_at_the_site() {
    let mut world = street();
    let at = world.party_at;
    let start = clock(&world);
    let events = world.apply(Command::MoveTo { cell: (41, 0) }).unwrap();
    assert_eq!(clock(&world) - start, 2, "41 steps take two minutes");
    assert_eq!(world.party_cell(), Some((41, 0)));
    assert_eq!(world.party_site, None);
    assert_eq!(
        events,
        [Event::ReachedCell {
            at,
            cell: (41, 0),
            on: world.date,
        }]
    );

    // Moving onto a site's cell stands the party at the site.
    let market = site(&world, "market");
    world.apply(Command::MoveTo { cell: (20, 0) }).unwrap();
    assert_eq!(world.party_site, Some(market));
}

#[test]
fn in_real_time_the_party_moves_as_the_clock_ticks() {
    let mut world = street();
    let (gate, palace) = (site(&world, "gate"), site(&world, "palace"));
    let at = world.party_at;
    world
        .apply(Command::SetTimeMode {
            mode: TimeMode::RealTime,
        })
        .unwrap();
    let start = clock(&world);

    let events = world.apply(Command::Walk { to: palace }).unwrap();
    assert_eq!(
        events,
        [Event::WalkStarted {
            at,
            to: (100, 0),
            cells: 100,
            minutes: 3,
        }]
    );
    assert_eq!(clock(&world), start, "ordering a walk spends no time");
    assert_eq!(world.party_cell(), Some((0, 0)));
    assert_eq!(world.party_site, None, "the party has left the gate");

    let moved = world.advance(1, AdvanceKind::Elapsed);
    assert!(moved.events.is_empty());
    assert_eq!(world.party_cell(), Some((40, 0)));
    world.advance(1, AdvanceKind::Elapsed);
    assert_eq!(world.party_cell(), Some((80, 0)));

    let moved = world.advance(5, AdvanceKind::Elapsed);
    assert_eq!(world.party_cell(), Some((100, 0)));
    assert_eq!(world.party_site, Some(palace));
    assert_eq!(
        moved.events,
        [Event::Walked {
            at,
            from: Some(gate),
            to: palace,
            on: world.date,
        }]
    );
    assert!(world.town_walk.is_none());
}

#[test]
fn a_bad_destination_is_refused_and_changes_nothing() {
    let mut world = street();
    let before = world.clone();
    for (cell, error) in [
        ((200, 0), CommandError::OffGrid),
        ((119, 0), CommandError::NotWalkable),
        ((120, 0), CommandError::Unreachable),
        ((0, 0), CommandError::AlreadyThere),
    ] {
        assert_eq!(world.apply(Command::MoveTo { cell }), Err(error));
        assert_eq!(world, before);
    }
}

#[test]
fn a_place_without_a_grid_refuses_cells_and_walks_to_sites_at_once() {
    let mut file = parse_world_file(FIRST_LEG).unwrap();
    file.towns.retain(|t| t.place != "sthepenhall");
    let mut world = load_world(&world_file_text(&file)).unwrap();
    assert_eq!(world.party_pos, None);
    assert_eq!(
        world.apply(Command::MoveTo { cell: (1, 1) }),
        Err(CommandError::NoTownGrid)
    );
    let palace = site(&world, "palace");
    let start = clock(&world);
    world.apply(Command::Walk { to: palace }).unwrap();
    assert_eq!(world.party_site, Some(palace));
    assert_eq!(clock(&world), start, "no grid, no distance to walk");
}

/// Travels to `stop`, eight hours at a time.
fn travel(world: &mut World, stop: &str) {
    let to = world.find_place(stop).unwrap();
    while world.party_at != to || world.journey.is_some() {
        let left = world
            .journey
            .map(|journey| journey.left())
            .unwrap_or_else(|| world.road_between(world.party_at, to).unwrap().length);
        world
            .apply(Command::Travel {
                to,
                time: time_on_foot(left).min(GameMinutes::from_hours(8)),
            })
            .unwrap();
        if world.journey.is_some() {
            assert_eq!(world.party_pos, None, "no town position on the road");
        }
    }
}

#[test]
fn leaving_clears_the_position_and_arriving_puts_the_party_on_the_gate() {
    let mut world = first_leg();
    travel(&mut world, "pheo");
    let pheo = world.place(world.party_at).unwrap();
    assert!(pheo.grid.is_none());
    assert_eq!(world.party_pos, None);

    travel(&mut world, "sthepenhall");
    travel(&mut world, "falls");
    travel(&mut world, "yhlgrym");
    let place = world.place(world.party_at).unwrap();
    let grid = place.grid.as_ref().unwrap();
    let gate = place.site(world.party_site.unwrap()).unwrap();
    assert_eq!(world.party_cell(), grid.site_cell(&gate.key));
}

fn person(world: &World, key: &str) -> PersonId {
    PersonId(world.people.iter().position(|p| p.key == key).unwrap() as u32)
}

#[test]
fn an_npc_is_nearby_within_two_cells_of_the_party() {
    let mut world = first_leg();
    travel(&mut world, "falls");
    travel(&mut world, "yhlgrym");
    let bren = person(&world, "bren");
    let (place, site) = world.current_site(bren).unwrap();
    assert_eq!(place, world.party_at);
    let place = world.place(place).unwrap();
    let grid = place.grid.clone().unwrap();
    let bren_cell = grid
        .site_cell(&place.site(site.unwrap()).unwrap().key)
        .unwrap();
    let reached = grid.reachable_from(&[world.party_cell().unwrap()]);
    let at_range = |range: u32| {
        (0..grid.depth())
            .flat_map(|y| (0..grid.width()).map(move |x| (x, y)))
            .find(|&(x, y)| {
                reached[y as usize][x as usize]
                    && x.abs_diff(bren_cell.0).max(y.abs_diff(bren_cell.1)) == range
            })
            .unwrap()
    };
    let (near, far) = (at_range(2), at_range(3));

    world.apply(Command::MoveTo { cell: far }).unwrap();
    assert!(
        !world.nearby_npcs().contains(&bren),
        "three cells is too far"
    );
    world.apply(Command::MoveTo { cell: near }).unwrap();
    assert!(
        world.nearby_npcs().contains(&bren),
        "two cells is near enough"
    );
    assert_eq!(world.current_site(bren).map(|(_, s)| s), Some(site));
}

#[test]
fn the_same_commands_give_the_same_positions() {
    let run = || {
        let mut world = first_leg();
        let mut cells = Vec::new();
        let palace = site(&world, "palace");
        let dock = site(&world, "dock");
        for command in [
            Command::MoveTo { cell: (8, 7) },
            Command::Walk { to: palace },
            Command::MoveTo { cell: (3, 2) },
            Command::Walk { to: dock },
        ] {
            world.apply(command).unwrap();
            cells.push(world.party_pos);
        }
        (world, cells)
    };
    let (first, first_cells) = run();
    let (second, second_cells) = run();
    assert_eq!(first_cells, second_cells);
    assert_eq!(first, second);
    assert_eq!(first.party_cell(), Some((16, 8)));
}
