//! The camp in the world (plan track T2): who sits where, and walking about
//! in it.

mod common;
use common::FIRST_LEG;
use std::collections::{BTreeMap, BTreeSet};
use varif_core::combat::live::{Footing, Spot, Way};
use varif_core::combat::Stands;
use varif_core::{
    load_world, parse_world_file, plan_camp, Bubble, BubbleError, Command, GameMinutes, MobId,
    PersonId, Role, ScatterTable, TravelMode, World, WorldCell, WorldGen, WorldMaps, SITS_APART,
};

fn ground(world: &World) -> WorldGen {
    let maps = WorldMaps::from_parts(
        include_bytes!("../../../data/world/maps/height.png"),
        include_str!("../../../data/world/maps/height.ron"),
        include_bytes!("../../../data/world/maps/biome.png"),
        include_str!("../../../data/world/maps/biome.ron"),
        include_str!("../../../data/world/maps/biome_table.ron"),
    )
    .unwrap();
    let scatter = include_str!("../../../data/world/maps/scatter.ron");
    let scatter = ScatterTable::from_text(scatter, &maps.table).unwrap();
    let file = parse_world_file(FIRST_LEG).unwrap();
    WorldGen::new(world.game_seed(), &file, maps).with_scatter(scatter)
}

/// The player and `others` more, two hours out on the falls road. The
/// others think less and less of the player, from 90 down.
fn on_the_road(others: usize) -> (World, WorldGen, Vec<PersonId>) {
    let mut world = load_world(FIRST_LEG).expect("the first leg data should load");
    let gen = ground(&world);
    let falls = world.find_place("falls").unwrap();
    let time = GameMinutes::new(120);
    world.apply(Command::Travel { to: falls, time }).unwrap();
    // Donold as many times over as it takes.
    let donold = world.person_by_key("donold").unwrap();
    let first = world.people.len() as u32;
    for i in 0..others as u32 {
        let mut friend = world.person(donold).unwrap().clone();
        friend.key = format!("friend{i}");
        friend.in_party = true;
        let role = friend.sheet.as_mut().map(|sheet| &mut sheet.role);
        let Some(Role::Npc { attitude, .. }) = role else {
            panic!("a follower has a sheet");
        };
        *attitude = 90 - i * 80 / others as u32;
        world.people.push(friend);
    }
    let company: Vec<_> = (first..first + others as u32).map(PersonId).collect();
    world.people[donold.index()].in_party = false;
    assert_eq!(world.party_ids().len(), others + 1);
    (world, gen, company)
}

fn pitch(world: &mut World, gen: &WorldGen) {
    let layout = plan_camp(world, gen, None).unwrap();
    world.apply(Command::PitchCamp { layout }).unwrap();
}

fn apart(a: WorldCell, b: WorldCell) -> i32 {
    (a.x - b.x).pow(2) + (a.y - b.y).pow(2)
}

#[test]
fn everyone_has_a_seat_and_the_fondest_sit_by_the_player() {
    let (mut world, gen, company) = on_the_road(5);
    assert!(world.camp_seats().is_empty(), "no camp yet");
    pitch(&mut world, &gen);
    let seats = world.camp_seats();
    assert_eq!(seats.len(), 6);
    let cells: BTreeSet<_> = seats.iter().map(|s| s.at).collect();
    assert_eq!(cells.len(), 6, "one to a seat");
    assert_eq!(Some(seats[0].person), world.player_id());
    let far = |id| {
        let seat = seats.iter().find(|s| s.person == id).unwrap();
        apart(seat.at, seats[0].at)
    };
    let (fondest, coldest) = (company[0], company[4]);
    assert!(far(fondest) < far(coldest));
    let least = company.iter().map(|&id| far(id)).min().unwrap();
    assert_eq!(far(fondest), least);
    assert!(world.standing(coldest).unwrap().attitude < SITS_APART);
}

/// The dead keep their place by the fire for three nights, where there is
/// one to spare, and nobody living goes without.
#[test]
fn the_dead_keep_their_seat_for_some_nights() {
    for others in [4, 8] {
        let (mut world, gen, company) = on_the_road(others);
        let fallen = company[0];
        let kill = Command::Kill {
            person: fallen,
            by: None,
        };
        world.apply(kill).unwrap();
        pitch(&mut world, &gen);
        let seats = world.camp_seats();
        assert_eq!(seats.len(), others, "everyone living sits");
        assert!(seats.iter().all(|seat| seat.person != fallen));
        let empty = world.empty_seats();
        assert!(empty.iter().all(|seat| seat.person == fallen));
        if others == 4 {
            assert_eq!(empty.len(), 1);
        }
        let cells = seats.iter().chain(&empty).map(|seat| seat.at);
        let cells: BTreeSet<_> = cells.collect();
        assert_eq!(cells.len(), seats.len() + empty.len(), "one to a seat");
        let minutes = varif_core::SEAT_EMPTY_DAYS * varif_core::calendar::MINUTES_PER_DAY;
        let later = varif_core::DebugCommand::AdvanceMinutes { minutes };
        world.apply(Command::Debug(later)).unwrap();
        assert!(world.empty_seats().is_empty());
    }
}

#[test]
fn a_big_company_shares_out_its_fires() {
    let (mut world, gen, company) = on_the_road(19);
    pitch(&mut world, &gen);
    let seats = world.camp_seats();
    assert_eq!(seats.len(), 20);
    let fires = &world.camp.as_ref().unwrap().fires;
    assert_eq!(fires.len(), 3);
    for (i, sit) in [7, 7, 6].into_iter().enumerate() {
        let here = seats.iter().filter(|s| s.fire == fires[i].at).count();
        assert_eq!(here, sit, "fire {i}");
    }
    let fire_of = |id| seats.iter().find(|s| s.person == id).unwrap().fire;
    assert_eq!(fire_of(company[0]), seats[0].fire);
    assert_eq!(fire_of(company[18]), fires[2].at);
}

#[test]
fn the_player_walks_round_the_camp_and_no_farther() {
    let (mut world, gen, _) = on_the_road(8);
    let halted = Bubble::drop_in(&world, &gen).unwrap().party;
    pitch(&mut world, &gen);
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    assert_eq!(bubble.party, world.camp_seats()[0].at, "by the fire");
    let camp = world.camp.clone().unwrap();
    let solid: BTreeSet<_> = camp.solid().collect();
    let before = world.clone();

    // Everywhere that can be reached, a step at a time.
    let mut seen = BTreeSet::from([bubble.party]);
    let mut open = vec![bubble.clone()];
    let mut turned_back = false;
    while let Some(from) = open.pop() {
        for (dx, dy) in [(0, -1), (1, 0), (0, 1), (-1, 0)] {
            let to = from.party.offset(dx, dy);
            if seen.contains(&to) {
                continue;
            }
            let mut walked = from.clone();
            match walked.step(&mut world, &gen, to) {
                Ok(_) => {
                    assert!(!solid.contains(&to), "through a tent at {to:?}");
                    assert!(camp.in_its_grounds(to));
                    seen.insert(to);
                    open.push(walked);
                }
                Err(BubbleError::LeavesCamp) => turned_back = true,
                Err(BubbleError::CannotStep(_)) => {}
                Err(error) => panic!("{error}"),
            }
        }
    }
    assert!(turned_back);
    for fire in &camp.fires {
        assert!(fire.seats.iter().any(|seat| seen.contains(seat)));
    }
    // The world has not noticed, and pulling out leaves the party on the
    // road where it halted.
    bubble.party = *seen.iter().next_back().unwrap();
    bubble.pull_out(&mut world, &gen).unwrap();
    assert_eq!(world, before);
    world.apply(Command::PackUp).unwrap();
    assert_eq!(Bubble::drop_in(&world, &gen).unwrap().party, halted);
}

/// Flat ground everywhere.
struct Flat;

impl Footing for Flat {
    fn at(&self, _: WorldCell) -> Option<(i16, u8)> {
        Some((0, 0))
    }
}

/// Casimir, 30 Dec 2026: nothing stops the player from going after someone.
/// A chase leads out of the camp, and off on horseback, where nobody walks
/// the road; afterwards the camp is there to go back to.
#[test]
fn a_chase_leads_out_of_the_camp_and_off_on_horseback() {
    for camps in [true, false] {
        let (mut world, gen, _) = on_the_road(1);
        if camps {
            pitch(&mut world, &gen);
        } else {
            world.travel_mode = TravelMode::Horse;
        }
        let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
        let began = bubble.party;
        let mob = MobId::new("wolf");
        world.apply(Command::MeetMobs { mob, count: 1 }).unwrap();
        let stands = Stands {
            player: Spot::middle(began),
            facing: Way::EAST,
            people: BTreeMap::new(),
        };
        assert!(world.fight_here(&Flat, &stands));
        let before = world.clone();
        let far = |cell: WorldCell| (cell.x - began.x).pow(2) + (cell.y - began.y).pow(2);
        let ways = [(0, -1), (1, 0), (0, 1), (-1, 0)];
        // As far off as each step can take them, or as near.
        let go = |bubble: &mut Bubble, world: &mut World, away: i32| {
            let mut to = ways.map(|(x, y)| bubble.party.offset(x, y));
            to.sort_by_key(|cell| -far(*cell) * away);
            to.iter().any(|to| bubble.step(world, &gen, *to).is_ok())
        };
        for _ in 0..80 {
            assert!(go(&mut bubble, &mut world, 1));
        }
        let camp = world.camp.clone();
        assert!(far(bubble.party) > 30 * 30, "{:?}", bubble.party);
        assert!(!camp.is_some_and(|camp| camp.in_its_grounds(bubble.party)));
        assert_eq!(world, before, "the world has them where it began");
        if !camps {
            continue;
        }
        world.fight = None;
        let was = far(bubble.party);
        for _ in 0..10 {
            assert!(go(&mut bubble, &mut world, -1), "back to the camp");
        }
        assert!(far(bubble.party) < was);
    }
}

#[test]
fn a_rough_halt_can_be_walked_about_too() {
    let (mut world, gen, _) = on_the_road(1);
    world.apply(Command::RoughHalt).unwrap();
    assert!(world.camp_seats().is_empty());
    let mut bubble = Bubble::drop_in(&world, &gen).unwrap();
    let here = bubble.party;
    let stepped = [(0, -1), (1, 0), (0, 1), (-1, 0)]
        .into_iter()
        .any(|(dx, dy)| bubble.step(&mut world, &gen, here.offset(dx, dy)).is_ok());
    assert!(stepped);
}
