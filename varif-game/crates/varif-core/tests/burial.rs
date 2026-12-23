//! The dead: each custom, right and wrong; carrying, searching, bringing
//! home and leaving them; and the graves on the road.

use varif_core::burial::{
    custom, BODY_DAYS, BODY_LOAD, BURIAL_REGARD, DAWN_REGARD, HOME_GOODWILL, LEFT_REGARD, URN_LOAD,
    WRONG_CUSTOM,
};
use varif_core::{
    load_world_with, Beyond, Command, CommandError, CrimeStatus, DeadDeed, DebugCommand, Distance,
    Event, FactionId, GameSave, Item, PersonId, PlaceId, Rest, Tend, TerrainEdits, Tone,
    TravelMode, World, MINUTES_PER_DAY,
};

mod common;

const FACTIONS: &str = include_str!("../../../data/factions.ron");
const TOWNSMAN: &str = "stablehand-maphlia-leukes";

/// The party in Sthepenhall, with a stablehand who has joined it.
fn start() -> World {
    let mut world = load_world_with(common::FIRST_LEG, Some(FACTIONS), &common::people()).unwrap();
    common::without_encounters(&mut world);
    let place = world.find_place("sthepenhall").unwrap();
    teleport(&mut world, place);
    let person = person(&world, TOWNSMAN);
    debug(&mut world, DebugCommand::JoinParty { person });
    world
}

fn teleport(world: &mut World, place: PlaceId) {
    debug(world, DebugCommand::Teleport { place, site: None });
}

fn to_town(world: &mut World) {
    let place = world.find_place("sthepenhall").unwrap();
    teleport(world, place);
}

fn debug(world: &mut World, command: DebugCommand) -> Vec<Event> {
    world.apply(Command::Debug(command)).unwrap()
}

fn person(world: &World, key: &str) -> PersonId {
    world.person_by_key(key).unwrap()
}

/// Takes the party a third of the way down the first road.
fn on_the_road(world: &mut World) -> PlaceId {
    let to = world.neighbours(world.party_at)[0].0;
    walk(world, to, 3);
    to
}

fn walk(world: &mut World, to: PlaceId, leagues: u32) {
    let walked = Distance::from_leagues(leagues);
    world.apply(Command::WalkRoad { to, walked }).unwrap();
}

/// `key` dead where the party is, a worshipper of `beyond`.
fn dead(world: &mut World, key: &str, beyond: Option<Beyond>) -> PersonId {
    let id = person(world, key);
    world.people[id.index()].sheet.as_mut().unwrap().worships = beyond;
    debug(world, DebugCommand::LeaveBody { person: id });
    id
}

fn tend(world: &mut World, person: PersonId, tend: Tend) -> Result<Vec<Event>, CommandError> {
    world.apply(Command::TendDead { person, tend })
}

fn lay(world: &mut World, person: PersonId, how: Rest) -> Result<Vec<Event>, CommandError> {
    let at_dawn = false;
    tend(world, person, Tend::LayToRest { how, at_dawn })
}

fn attitude(world: &World, id: PersonId) -> u32 {
    world.standing(id).unwrap().attitude
}

fn deeds(events: &[Event]) -> Vec<DeadDeed> {
    let deed = |e: &Event| match e {
        Event::Dead { deed, .. } => Some(*deed),
        _ => None,
    };
    events.iter().filter_map(deed).collect()
}

fn give(world: &mut World, id: PersonId, name: &str, story: bool) {
    let item = Item {
        story,
        ..Item::goods(name, 1)
    };
    let sheet = world.people[id.index()].sheet.as_mut().unwrap();
    sheet.inventory.push(item);
}

fn has(world: &World, name: &str) -> bool {
    let sheet = world.player().unwrap().sheet.as_ref().unwrap();
    sheet.inventory.iter().any(|item| item.name == name)
}

fn hostility(world: &World, id: PersonId) -> u32 {
    let faction = &world.people[id.index()].sheet.as_ref().unwrap().primary;
    world.base_hostility_toward(faction, &FactionId::PLAYER)
}

/// Decided, Casimir, 22 Dec 2026.
#[test]
fn each_custom_is_right_and_the_others_are_not() {
    use Rest::*;
    assert_eq!(custom(Some(Beyond::Phionyx)), [Pyre]);
    assert_eq!(custom(Some(Beyond::Ilys)), [Pyre]);
    assert_eq!(custom(Some(Beyond::Drake)), [Grave, Tomb]);
    assert_eq!(custom(Some(Beyond::Khaska)), [Urn]);
    for other in [None, Some(Beyond::Khodos), Some(Beyond::Demios)] {
        assert_eq!(custom(other), [Grave]);
    }
    let everyone = Beyond::ALL.map(Some).into_iter().chain([None]);
    for beyond in everyone {
        for how in Rest::ALL {
            let mut world = start();
            on_the_road(&mut world);
            let donold = person(&world, "donold");
            let id = dead(&mut world, "haskel", beyond);
            let (regard, hostile) = (attitude(&world, donold), hostility(&world, id));
            let now = world.absolute_minute();
            lay(&mut world, id, how).unwrap();
            let took = world.absolute_minute() - now;
            assert_eq!(took, if how == Grave { 120 } else { 240 });
            let right = custom(beyond).contains(&how);
            let (more, worse) = if right {
                (BURIAL_REGARD, 0)
            } else {
                (0, WRONG_CUSTOM)
            };
            assert_eq!(
                attitude(&world, donold),
                regard + more,
                "{beyond:?} {how:?}"
            );
            assert_eq!(hostility(&world, id), hostile + worse, "{beyond:?} {how:?}");
            assert_eq!(world.marks.len(), 1);
            assert_eq!(world.bodies.len(), usize::from(how == Urn));
        }
    }
}

#[test]
fn a_tomb_takes_rock_and_a_grave_is_only_dug_once() {
    let mut world = start();
    let id = dead(&mut world, "haskel", Some(Beyond::Drake));
    let tomb = lay(&mut world, id, Rest::Tomb);
    assert_eq!(tomb, Err(CommandError::NoRockHere));
    lay(&mut world, id, Rest::Grave).unwrap();
    let again = lay(&mut world, id, Rest::Grave);
    assert_eq!(again, Err(CommandError::NoBodyHere));
}

#[test]
fn a_kraiark_speaks_at_dawn() {
    let mut world = start();
    let id = dead(&mut world, "haskel", None);
    let dawn = Tend::LayToRest {
        how: Rest::Grave,
        at_dawn: true,
    };
    let alone = tend(&mut world, id, dawn);
    assert_eq!(alone, Err(CommandError::NoKraiarkHere));

    let kraiark = person(&world, "drakos");
    debug(&mut world, DebugCommand::JoinParty { person: kraiark });
    let donold = person(&world, "donold");
    let before = attitude(&world, donold);
    let events = tend(&mut world, id, dawn).unwrap();
    assert!(matches!(
        deeds(&events)[..],
        [DeadDeed::LaidToRest { right: true, kraiark: Some(by), .. }] if by == kraiark
    ));
    assert_eq!(attitude(&world, donold), before + DAWN_REGARD);
    let tale = world.tales.last().unwrap();
    assert_eq!((tale.tone, tale.size), (Tone::Honoured, 1));
    assert!((6..=10).contains(&world.hour), "{}", world.hour);
}

/// Every way of dying near the party leaves a body, and dying elsewhere
/// leaves none for the party to find.
#[test]
fn only_those_who_die_near_leave_a_body() {
    let mut world = start();
    let near = world.nearby_npcs()[0];
    let far = person(&world, "drakos");
    for (id, bodies) in [(far, 0), (near, 1)] {
        let kill = Command::Kill {
            person: id,
            by: None,
        };
        world.apply(kill).unwrap();
        assert_eq!(world.bodies.len(), bodies);
    }
    assert_eq!(world.bodies[0].person, near);
}

#[test]
fn a_body_is_carried_on_a_spare_horse_and_brought_home() {
    let mut world = start();
    let to = on_the_road(&mut world);
    let leukes = dead(&mut world, TOWNSMAN, None);
    let none = tend(&mut world, leukes, Tend::Carry);
    assert_eq!(none, Err(CommandError::NothingToCarryThem));

    common::travel_by(&mut world, TravelMode::Horse);
    let full = tend(&mut world, leukes, Tend::Carry);
    assert_eq!(full, Err(CommandError::NothingToCarryThem), "all ridden");
    let mut spare = world.animals[0].clone();
    spare.name = "Spare".to_string();
    world.animals.push(spare);
    let load = world.party_load();
    tend(&mut world, leukes, Tend::Carry).unwrap();
    assert_eq!(world.party_load(), load + BODY_LOAD);

    let regard = attitude(&world, person(&world, "donold"));
    let not_here = tend(&mut world, leukes, Tend::BringHome);
    assert_eq!(not_here, Err(CommandError::NobodyToTakeThem));
    teleport(&mut world, to);
    let donold = person(&world, "donold");
    assert_eq!(attitude(&world, donold), regard, "they were not left");
    to_town(&mut world);
    let before = hostility_of_kin(&world, leukes);
    tend(&mut world, leukes, Tend::BringHome).unwrap();
    let after = hostility_of_kin(&world, leukes);
    assert_eq!(after, before.saturating_sub(HOME_GOODWILL));
    assert!(world.bodies.is_empty());
    assert_eq!(world.party_load(), load);
}

fn hostility_of_kin(world: &World, id: PersonId) -> u32 {
    let kin = world.recording_factions(Some(id), None);
    let kin = kin.into_iter().map(|(faction, ..)| faction);
    let mut kin = kin.filter(|f| *f != FactionId::PLAYER);
    world.base_hostility_toward(&kin.next().unwrap(), &FactionId::PLAYER)
}

/// If Donold dies on the road: his Line holds it against the player, less
/// when he is brought home, and all the Neck hears either way.
#[test]
fn donold_is_brought_home_or_left() {
    let mut world = start();
    on_the_road(&mut world);
    let donold = dead(&mut world, "donold", None);
    let lost = |world: &World| {
        let theirs = world.crimes.iter().filter(|c| c.victim == Some(donold));
        theirs.map(|c| c.status).collect::<Vec<_>>()
    };
    assert_eq!(lost(&world), [CrimeStatus::Open]);
    let mut brought = world.clone();
    common::travel_by(&mut brought, TravelMode::Caravan);
    tend(&mut brought, donold, Tend::Carry).unwrap();
    to_town(&mut brought);
    tend(&mut brought, donold, Tend::BringHome).unwrap();
    assert_eq!(lost(&brought), [CrimeStatus::Paid]);
    let tale = brought.tales.last().unwrap();
    assert_eq!((tale.tone, tale.size), (Tone::Honoured, 3));

    let leukes = person(&world, TOWNSMAN);
    let regard = attitude(&world, leukes);
    to_town(&mut world);
    assert_eq!(attitude(&world, leukes), regard - LEFT_REGARD);
    let tale = world.tales.last().unwrap();
    assert_eq!((tale.tone, tale.size), (Tone::Feared, 3));
    assert_eq!(lost(&world), [CrimeStatus::Open]);
    // Once, however often they come and go.
    let regard = attitude(&world, leukes);
    world.apply(Command::Wait { hours: 1 }).unwrap();
    assert_eq!(attitude(&world, leukes), regard);
}

#[test]
fn killing_donold_is_a_feared_tale() {
    let mut world = start();
    let donold = person(&world, "donold");
    let by = world.player_id();
    world.apply(Command::Kill { person: donold, by }).unwrap();
    let tale = world.tales.last().unwrap();
    assert_eq!((tale.tone, tale.size), (Tone::Feared, 3));
}

#[test]
fn an_urn_goes_to_their_kin_or_a_krypt_of_khaska() {
    let mut world = start();
    on_the_road(&mut world);
    let load = world.party_load();
    let id = dead(&mut world, "haskel", Some(Beyond::Khaska));
    lay(&mut world, id, Rest::Urn).unwrap();
    assert_eq!(world.party_load(), load + URN_LOAD, "it needs no horse");
    let here = tend(&mut world, id, Tend::BringHome);
    assert_eq!(here, Err(CommandError::NobodyToTakeThem));
    let place = world.find_place("klate").unwrap();
    let site = world.place(place).unwrap().find_site("krypt");
    debug(&mut world, DebugCommand::Teleport { place, site });
    assert_eq!(world.krypt_here(), Some(Beyond::Khaska));
    tend(&mut world, id, Tend::BringHome).unwrap();
    assert!(world.bodies.is_empty());
}

/// People are never goods: whatever is carried, no pack shows a person.
#[test]
fn the_dead_are_in_nobodys_pack() {
    let mut world = start();
    let pack = world.party_pack();
    let id = dead(&mut world, "haskel", Some(Beyond::Khaska));
    lay(&mut world, id, Rest::Urn).unwrap();
    assert_eq!(world.party_pack(), pack);
}

#[test]
fn searching_someone_the_player_did_not_kill_offends_the_grymsiere() {
    let mut world = start();
    let id = person(&world, "haskel");
    give(&mut world, id, "ledger", false);
    dead(&mut world, "haskel", None);
    let warned = tend(&mut world, id, Tend::Search).unwrap();
    assert!(matches!(warned[..], [Event::GraveActWarned { .. }]));
    assert!(!has(&world, "ledger"));
    tend(&mut world, id, Tend::Search).unwrap();
    assert!(has(&world, "ledger"));
    assert_eq!(world.favor.standing(Beyond::Grymsiere), -1);
    let empty = tend(&mut world, id, Tend::Search);
    assert_eq!(empty, Err(CommandError::NothingToTake));

    // A companion's things, and those of someone the player killed.
    let mut world = start();
    let leukes = person(&world, TOWNSMAN);
    let near = world.nearby_npcs()[0];
    give(&mut world, leukes, "whistle", false);
    give(&mut world, near, "ring", false);
    dead(&mut world, TOWNSMAN, None);
    let by = world.player_id();
    world.apply(Command::Kill { person: near, by }).unwrap();
    for (id, item) in [(leukes, "whistle"), (near, "ring")] {
        tend(&mut world, id, Tend::Search).unwrap();
        assert!(has(&world, item));
    }
    assert_eq!(world.favor.standing(Beyond::Grymsiere), 0);
}

#[test]
fn a_body_nobody_tends_is_gone_but_never_a_storys_item() {
    let mut world = start();
    let (haskel, pell) = (person(&world, "haskel"), person(&world, "pell"));
    give(&mut world, haskel, "ledger", false);
    give(&mut world, pell, "letter", true);
    dead(&mut world, "haskel", None);
    dead(&mut world, "pell", None);
    let day = MINUTES_PER_DAY;
    for left in [2, 1] {
        assert_eq!(world.bodies.len(), left);
        let minutes = day * BODY_DAYS as u32;
        debug(&mut world, DebugCommand::AdvanceMinutes { minutes });
    }
    assert_eq!(world.bodies[0].person, pell);
    // Taking it is no robbery, and it is not buried with anyone either.
    let mut buried = world.clone();
    lay(&mut buried, pell, Rest::Grave).unwrap();
    tend(&mut world, pell, Tend::Search).unwrap();
    assert!(has(&buried, "letter") && has(&world, "letter"));
    assert_eq!(world.favor.standing(Beyond::Grymsiere), 0);
}

#[test]
fn a_grave_on_the_road_is_passed_again() {
    let mut world = start();
    let home = world.party_at;
    let to = on_the_road(&mut world);
    let id = dead(&mut world, "haskel", None);
    lay(&mut world, id, Rest::Grave).unwrap();
    let passed = [DeadDeed::Passed { how: Rest::Grave }];
    let seen = |world: &mut World, to, leagues| {
        let walked = Distance::from_leagues(leagues);
        let events = world.apply(Command::WalkRoad { to, walked }).unwrap();
        deeds(&events)
    };
    assert_eq!(seen(&mut world, to, 4), [], "just dug");
    teleport(&mut world, home);
    assert_eq!(seen(&mut world, to, 1), []);
    assert_eq!(seen(&mut world, to, 3), passed);
    assert_eq!(seen(&mut world, to, 4), []);
}

/// Led away in bonds, the party did not choose to leave anyone.
#[test]
fn captives_are_not_blamed_for_the_dead() {
    let mut world = start();
    on_the_road(&mut world);
    let donold = person(&world, "donold");
    dead(&mut world, TOWNSMAN, None);
    let regard = attitude(&world, donold);
    debug(
        &mut world,
        DebugCommand::Capture {
            kind: varif_core::CaptorKind::Robbers,
            by: None,
            away: vec![],
        },
    );
    debug(&mut world, DebugCommand::LetGo);
    to_town(&mut world);
    assert!(attitude(&world, donold) >= regard - LEFT_REGARD);
}

#[test]
fn a_save_keeps_the_dead_and_an_old_one_has_none() {
    let mut world = start();
    let save = |world: &World| GameSave::new(world, None, &TerrainEdits::default());
    let text = save(&world).to_ron().unwrap();
    assert!(!text.contains("bodies") && !text.contains("marks:"));
    on_the_road(&mut world);
    let haskel = dead(&mut world, "haskel", None);
    dead(&mut world, "pell", None);
    lay(&mut world, haskel, Rest::Pyre).unwrap();
    let text = save(&world).to_ron().unwrap();
    assert_eq!(GameSave::from_ron(&text).unwrap().world, world);
}

/// The page offers what can be done, and every choice on it that is not
/// greyed out works.
#[test]
fn every_choice_on_the_page_can_be_made() {
    let mut world = start();
    assert!(world.dead_page().is_none());
    on_the_road(&mut world);
    let id = person(&world, "haskel");
    give(&mut world, id, "ledger", false);
    dead(&mut world, "haskel", Some(Beyond::Khaska));
    common::travel_by(&mut world, TravelMode::Caravan);
    let page = world.dead_page().unwrap();
    assert!(page.lines[1].contains("Khaska"), "{:?}", page.lines);
    assert_eq!(page.choices.len(), 6);
    for choice in page.choices {
        assert_eq!(choice.why_not, None);
        world.clone().apply(choice.command).unwrap();
    }
}
