//! Perilous roads (Death and Capture, S9): who may kill the player, and only
//! once it has been turned on.

use varif_core::captivity::CaptorKind;
use varif_core::combat::{Fate, Outcome, FOES};
use varif_core::{
    load_world_with, Command, CrimeReport, DebugCommand, Distance, Event, GameSave, PersonId,
    RobberChoice, TerrainEdits, World,
};

mod common;

const FACTIONS: &str = include_str!("../../../data/factions.ron");
const LOST: &str = "the party loses";

fn start(perilous: bool) -> World {
    let mut world = load_world_with(common::FIRST_LEG, Some(FACTIONS), &common::people()).unwrap();
    common::without_encounters(&mut world);
    let place = world.find_place("sthepenhall").unwrap();
    debug(&mut world, DebugCommand::Teleport { place, site: None });
    debug(&mut world, DebugCommand::SetPerilousRoads { on: perilous });
    world
}

fn debug(world: &mut World, command: DebugCommand) {
    world.apply(Command::Debug(command)).unwrap();
}

/// Stopped by robbers on the road, and fighting them.
fn against_robbers(perilous: bool) -> World {
    let mut world = start(perilous);
    let to = world.neighbours(world.party_at)[0].0;
    let walked = Distance::ZERO;
    world.apply(Command::WalkRoad { to, walked }).unwrap();
    debug(&mut world, DebugCommand::MeetRobbers);
    let fight = Command::AnswerRobbers(RobberChoice::Fight);
    world.apply(fight).unwrap();
    world
}

/// Fighting a guard, wanted or not.
fn against_a_guard(perilous: bool, wanted: bool) -> World {
    let mut world = start(perilous);
    let person = world.person_by_key("guard-sthepenhall-maphlia-eleyna");
    let person = person.unwrap();
    let (place, site) = world.current_site(person).unwrap();
    debug(&mut world, DebugCommand::Teleport { place, site });
    world.apply(Command::BeginFight { person }).unwrap();
    if wanted {
        let report = CrimeReport {
            kind: "murder".to_string(),
            offender: world.player_id().unwrap(),
            victim: None,
            place: Some(place),
        };
        // Set down while the fight is on, so past the commands.
        let fight = world.fight.take();
        world.apply(Command::RecordCrime(report)).unwrap();
        world.fight = fight;
    }
    world
}

/// How the fight ends for the player, over `draws` fights the party has all
/// but lost, each with a seed of its own.
fn fates(world: &World, draws: u64) -> [u32; 3] {
    let player = world.player_id().unwrap();
    let [mut killed, mut held, mut other] = [0; 3];
    for seed in 0..draws {
        let mut world = world.clone();
        let active = world.fight.as_mut().unwrap();
        active.fight.seed = seed;
        for (key, id) in &active.people {
            if world.people[id.index()].in_party {
                let fallen = active.fight.fighters.get_mut(key).unwrap();
                fallen.standing = varif_core::combat::Standing::Downed;
            }
        }
        let events = world.apply(Command::AutoResolve).unwrap();
        let lost = |e: &Event| matches!(e, Event::FightEnded { outcome, .. } if *outcome == Outcome::Won(FOES));
        assert!(events.iter().any(lost), "{LOST}");
        if dead(&world, player) {
            assert!(world.pylgrym_dead() && world.closing_page().is_some());
            killed += 1;
        } else if world.is_held() {
            held += 1;
        } else {
            other += 1;
        }
    }
    [killed, held, other]
}

fn dead(world: &World, id: PersonId) -> bool {
    world.person(id).unwrap().dead
}

/// Off, neither robbers nor guards kill the player, however often they win.
#[test]
fn off_nobody_on_the_roads_kills_the_player() {
    let [killed, ..] = fates(&against_robbers(false), 5_000);
    assert_eq!(killed, 0);
    let wanted = against_a_guard(false, true);
    assert_eq!(fates(&wanted, 5_000), [0, 5_000, 0]);
}

/// On, they may, and it is still not what they usually do.
#[test]
fn on_they_may_and_seldom_do() {
    let [killed, held, other] = fates(&against_robbers(true), 1_000);
    assert!((50..200).contains(&killed), "{killed} {held} {other}");
    let [killed, held, other] = fates(&against_a_guard(true, true), 1_000);
    assert!((50..200).contains(&killed), "{killed} {held} {other}");
    assert_eq!(other, 0);
    // Guards who do not want the player for anything have no cause to.
    let unwanted = against_a_guard(true, false);
    let [killed, held, _] = fates(&unwanted, 300);
    assert_eq!((killed, held), (0, 0));
}

/// Nobody has killing as what they mean to do, and a family's own rule stays
/// as it was.
#[test]
fn killing_is_never_the_default() {
    let world = start(true);
    for faction in &world.factions {
        let table = world.defeat_table(&faction.id);
        for rule in [&table.player, &table.followers] {
            for kind in CaptorKind::ALL {
                let on = rule.on_perilous_roads(kind);
                assert_eq!(on.default, rule.default);
                assert_ne!(on.default, Fate::Kill, "{:?}", faction.id);
                assert!(on.problem().is_none());
            }
            let family = rule.on_perilous_roads(CaptorKind::Family);
            assert_eq!(family, *rule);
        }
    }
}

#[test]
fn old_saves_have_it_off() {
    for on in [false, true] {
        let world = start(on);
        let text = GameSave::new(&world, None, &TerrainEdits::default());
        let text = text.to_ron().unwrap();
        assert_eq!(text.contains("perilous_roads"), on);
        assert_eq!(GameSave::from_ron(&text).unwrap().world, world);
    }
}
