//! NPCs walk between sites across a town grid when their schedule moves them.

mod common;
use common::FIRST_LEG;
use varif_core::{
    load_world, parse_world_file, world_file_text, AdvanceKind, CellPos, Command, PersonId, Replay,
    Schedule, SiteId, Span, Whereabouts, World,
};

/// Sthepenhall laid out as one long street: the gate at cell 0 and the
/// palace at cell 100, so a walk between them takes three minutes.
fn street_file() -> varif_core::WorldFile {
    let mut file = parse_world_file(FIRST_LEG).unwrap();
    let grid = file
        .towns
        .iter_mut()
        .find(|t| t.place == "sthepenhall")
        .unwrap();
    let width = 121;
    grid.height = vec!["0".repeat(width)];
    grid.walkable = vec![".".repeat(width)];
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
    file
}

fn street() -> World {
    load_world(&world_file_text(&street_file())).unwrap()
}

fn person(world: &World, key: &str) -> PersonId {
    PersonId(world.people.iter().position(|p| p.key == key).unwrap() as u32)
}

fn site(world: &World, key: &str) -> SiteId {
    world.place(world.party_at).unwrap().find_site(key).unwrap()
}

/// Bren stands at Sthepenhall's gate for hour 0 of each day and at its palace
/// for the other 23. The world starts at hour 0.
fn gate_then_palace(world: &mut World) -> PersonId {
    let bren = person(world, "bren");
    let at = world.party_at;
    let span = |hours, site| Span {
        hours,
        whereabouts: Whereabouts {
            place: at,
            site: Some(site),
            on_the_road: None,
        },
    };
    let schedule = Schedule {
        spans: vec![
            span(1, site(world, "gate")),
            span(23, site(world, "palace")),
        ],
    };
    world
        .apply(Command::SetSchedule {
            person: bren,
            schedule,
        })
        .unwrap();
    assert_eq!(world.hour, 0);
    bren
}

#[test]
fn an_npc_walks_to_their_new_site_when_the_hour_turns() {
    let mut world = street();
    let bren = gate_then_palace(&mut world);
    let near = |world: &World, x: u32| {
        let at = world.npc_cell(bren).unwrap().0;
        assert!(at.abs_diff(x) <= 4, "he loiters near {x}, at {at}");
    };
    near(&world, 0);

    world.apply(Command::Wait { hours: 1 }).unwrap();
    assert_eq!(
        world.current_site(bren).unwrap().1,
        Some(site(&world, "palace"))
    );
    // He sets off on the hour, from where he was loitering.
    near(&world, 0);
    let (from, _) = world.npc_cell(bren).unwrap();

    world.advance(1, AdvanceKind::Spend);
    let at = |x| Some(CellPos::at_cell((x, 0)));
    assert_eq!(world.npc_pos(bren), at(from + 40));
    world.advance(1, AdvanceKind::Spend);
    assert_eq!(world.npc_pos(bren), at(from + 80));
    world.advance(1, AdvanceKind::Spend);
    near(&world, 100);
    assert!(world.npc_walks.is_empty(), "the walk ends at the palace");
}

#[test]
fn someone_still_walking_over_is_not_yet_near() {
    let mut world = street();
    let bren = gate_then_palace(&mut world);
    world.apply(Command::MoveTo { cell: (100, 0) }).unwrap();
    assert_eq!((world.hour, world.minute), (0, 3));
    world.advance(57, AdvanceKind::Spend);
    assert_eq!(
        world.current_site(bren).unwrap().1,
        Some(site(&world, "palace"))
    );
    assert!(
        !world.nearby_npcs().contains(&bren),
        "he is still at the gate"
    );

    world.advance(2, AdvanceKind::Spend);
    assert!(!world.nearby_npcs().contains(&bren), "twenty cells away");
    world.advance(1, AdvanceKind::Spend);
    assert!(world.nearby_npcs().contains(&bren), "he has arrived");
}

/// A walk starts on the hour inside a longer advance, and a new schedule
/// ends it.
#[test]
fn a_walk_starts_on_the_hour_inside_a_longer_advance_and_a_new_schedule_ends_it() {
    let mut world = street();
    let bren = gate_then_palace(&mut world);
    world.advance(61, AdvanceKind::Spend);
    assert_eq!((world.hour, world.minute), (1, 1));
    // Forty cells from where he was loitering, near the gate at cell 0.
    let (x, _) = world.npc_cell(bren).unwrap();
    assert!((40..=44).contains(&x), "{x}");
    assert!(world.npc_walks.contains_key(&bren));
    world
        .apply(Command::SetSchedule {
            person: bren,
            schedule: Schedule::default(),
        })
        .unwrap();
    assert!(!world.npc_walks.contains_key(&bren));
}

#[test]
fn without_a_grid_the_npc_is_simply_there() {
    let mut file = street_file();
    file.towns.retain(|t| t.place != "sthepenhall");
    let mut world = load_world(&world_file_text(&file)).unwrap();
    let bren = gate_then_palace(&mut world);
    world.apply(Command::Wait { hours: 1 }).unwrap();
    assert!(world.npc_walks.is_empty());
    assert_eq!(world.npc_cell(bren), None, "there is no grid to stand on");
    assert_eq!(
        world.current_site(bren).unwrap().1,
        Some(site(&world, "palace"))
    );
}

#[test]
fn a_replay_puts_every_walker_where_they_were() {
    let mut world = street();
    let bren = gate_then_palace(&mut world);
    let mut replay = Replay::new(&world);
    replay
        .apply(&mut world, Command::MoveTo { cell: (30, 0) })
        .unwrap();
    replay.advance(&mut world, 59, AdvanceKind::Spend);
    replay.advance(&mut world, 1, AdvanceKind::Spend);
    assert!(world.npc_walks.contains_key(&bren));
    let played = replay.replay().unwrap();
    assert_eq!(played.npc_pos(bren), world.npc_pos(bren));
    assert_eq!(played, world);
}
