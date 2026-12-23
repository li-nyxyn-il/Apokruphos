//! Taking captives (Death and Capture, S7): who can be taken, where they are,
//! how they get away, and what can be done with them.

use varif_core::captives::{
    JOINS_AT, NIGHT_REGARD, RANSOM_REMEMBERED, RELEASE_REGARD, ROBBER_GOODWILL,
};
use varif_core::captivity::CaptorKind;
use varif_core::combat::{Fate, Standing};
use varif_core::favor::Beyond;
use varif_core::{
    load_world_with, CaptiveDeal, CaptiveEnd, Command, CommandError, DebugCommand, Distance, Event,
    FactionId, GameSave, Item, ItemType, PersonId, PlaceId, RobberChoice, TerrainEdits, Tone,
    World,
};

mod common;

const FACTIONS: &str = include_str!("../../../data/factions.ron");
const TOWNSMAN: &str = "stablehand-maphlia-leukes";
const GUARD: &str = "guard-sthepenhall-maphlia-eleyna";

/// The party in Sthepenhall.
fn start() -> World {
    let mut world = load_world_with(common::FIRST_LEG, Some(FACTIONS), &common::people()).unwrap();
    common::without_encounters(&mut world);
    let place = world.find_place("sthepenhall").unwrap();
    teleport(&mut world, place);
    world
}

fn teleport(world: &mut World, place: PlaceId) {
    debug(world, DebugCommand::Teleport { place, site: None }).unwrap();
}

fn debug(world: &mut World, command: DebugCommand) -> Result<Vec<Event>, CommandError> {
    world.apply(Command::Debug(command))
}

fn person(world: &World, key: &str) -> PersonId {
    world.person_by_key(key).unwrap()
}

fn take(world: &mut World, person: PersonId) -> Result<Vec<Event>, CommandError> {
    debug(world, DebugCommand::TakeCaptive { person })
}

fn take_townsman(world: &mut World) -> PersonId {
    let id = person(world, TOWNSMAN);
    take(world, id).unwrap();
    id
}

fn guard_of(world: &World, id: PersonId) -> PersonId {
    world.person(id).unwrap().captive.unwrap().guard
}

fn deal(
    world: &mut World,
    person: PersonId,
    deal: CaptiveDeal,
) -> Result<Vec<Event>, CommandError> {
    world.apply(Command::Captives { person, deal })
}

fn attitude(world: &World, id: PersonId) -> u32 {
    world.standing(id).unwrap().attitude
}

fn how_it_ended(events: &[Event]) -> Vec<CaptiveEnd> {
    let gone = |e: &Event| match e {
        Event::CaptiveGone { how, .. } => Some(*how),
        _ => None,
    };
    events.iter().filter_map(gone).collect()
}

fn set_attitude(world: &mut World, person: PersonId, index: u32) {
    world.apply(Command::SetAttitude { person, index }).unwrap();
}

/// Robbers beaten on the road, with fates still to choose.
fn beaten_robbers() -> World {
    let mut world = start();
    let to = world.neighbours(world.party_at)[0].0;
    let walked = Distance::ZERO;
    world.apply(Command::WalkRoad { to, walked }).unwrap();
    debug(&mut world, DebugCommand::MeetRobbers).unwrap();
    let fight = Command::AnswerRobbers(RobberChoice::Fight);
    world.apply(fight).unwrap();
    let active = world.fight.as_mut().unwrap();
    for (key, id) in &active.people {
        if !world.people[id.index()].in_party {
            // At 1 health they would run.
            let robber = active.fight.fighters.get_mut(key).unwrap();
            robber.standing = Standing::Downed;
        }
    }
    world.apply(Command::AutoResolve).unwrap();
    assert!(!world.fight.as_ref().unwrap().fates_due.is_empty());
    world
}

/// Captures as many of the fallen as can be watched, and leaves the rest.
fn capture_all(world: &mut World) -> Vec<PersonId> {
    let due: Vec<_> = world
        .fight
        .as_ref()
        .unwrap()
        .fates_due
        .iter()
        .copied()
        .collect();
    for fighter in due {
        let choose = |fate| Command::ChooseFate { fighter, fate };
        match world.apply(choose(Fate::Capture)) {
            Ok(_) => {}
            Err(CommandError::NobodyToGuard) => {
                world.apply(choose(Fate::Leave)).unwrap();
            }
            Err(other) => panic!("{other}"),
        }
    }
    assert!(world.fight.is_none());
    world.captives()
}

/// Says the line whose action gives up a captive.
fn give_up(world: &mut World, to: PersonId, ransom: bool) -> Vec<Event> {
    let site = world.current_site(to).unwrap();
    let go = DebugCommand::Teleport {
        place: site.0,
        site: site.1,
    };
    debug(world, go).unwrap();
    world.apply(Command::Interact { person: to }).unwrap();
    let mark = if ransom {
        "is yours again for"
    } else {
        "I have brought you"
    };
    let lines = world.dialogue_options(to);
    let line = lines.iter().position(|line| line.text.contains(mark));
    let line = line.unwrap_or_else(|| panic!("{mark} is not in {lines:?}"));
    let events = world.apply(Command::Say { line }).unwrap();
    world.apply(Command::EndConversation).unwrap();
    events
}

#[test]
fn a_beaten_foe_walks_bound_with_the_party() {
    let mut world = beaten_robbers();
    let free = world.party().count() - 1;
    let fallen = world.fight.as_ref().unwrap().fates_due.len();
    let captives = capture_all(&mut world);
    assert_eq!(captives.len(), free.min(fallen));
    let mut guards: Vec<_> = captives.iter().map(|id| guard_of(&world, *id)).collect();
    guards.dedup();
    assert_eq!(guards.len(), captives.len(), "each has their own");
    assert!(!guards.contains(&world.player_id().unwrap()));
    for id in captives {
        assert!(world.person(id).unwrap().captive.unwrap().began_it);
        assert!(!world.person(id).unwrap().in_party);
    }
    let text = GameSave::new(&world, None, &TerrainEdits::default());
    let text = text.to_ron().unwrap();
    assert_eq!(GameSave::from_ron(&text).unwrap().world, world);
}

/// Wherever the party goes and whatever the hour, a captive is there and in
/// nobody's town.
#[test]
fn no_captive_is_ever_in_two_places() {
    let mut world = start();
    let id = take_townsman(&mut world);
    let here = |world: &World| {
        assert_eq!(
            world.current_site(id),
            Some((world.party_at, world.party_site))
        );
        let among = |place| world.residents(place).any(|p| p.key == TOWNSMAN);
        let places = 0..world.places.len() as u32;
        assert!(!places.map(PlaceId).any(among));
        assert!(!world.nearby_npcs().contains(&id));
        assert!(!world.npc_walks.contains_key(&id));
    };
    for _ in 0..30 {
        here(&world);
        world.apply(Command::Wait { hours: 1 }).unwrap();
    }
    let yhlgrym = world.find_place("yhlgrym").unwrap();
    teleport(&mut world, yhlgrym);
    here(&world);
}

#[test]
fn only_adults_and_only_one_for_each_companion() {
    let mut world = start();
    let id = person(&world, TOWNSMAN);
    let years = |world: &mut World, age| {
        world.people[id.index()].sheet.as_mut().unwrap().age = age;
    };
    years(&mut world, 17);
    assert_eq!(take(&mut world, id), Err(CommandError::TooYoungToHold));
    years(&mut world, 18);
    // Nobody to watch them but the Pylgrym.
    for person in world.people.iter_mut().filter(|p| p.in_party) {
        let player = person.sheet.as_ref().is_some_and(|s| s.role.is_player());
        person.in_party = player;
    }
    assert_eq!(take(&mut world, id), Err(CommandError::NobodyToGuard));
}

#[test]
fn losing_the_one_who_watches_frees_them() {
    let mut world = start();
    let id = take_townsman(&mut world);
    let person = guard_of(&world, id);
    let events = world.apply(Command::Kill { person, by: None }).unwrap();
    assert_eq!(how_it_ended(&events), [CaptiveEnd::Unwatched]);
    assert!(world.captives().is_empty());

    // So does being held.
    let mut world = start();
    take_townsman(&mut world);
    let capture = DebugCommand::Capture {
        kind: CaptorKind::Robbers,
        by: None,
        away: Vec::new(),
    };
    let events = debug(&mut world, capture).unwrap();
    assert_eq!(how_it_ended(&events), [CaptiveEnd::Unwatched]);
}

/// Bound, they are given no orders and are not there to be fought.
#[test]
fn a_captive_has_no_part_in_a_fight() {
    let mut world = start();
    let id = take_townsman(&mut world);
    let attack = Command::BeginFight { person: id };
    assert_eq!(world.apply(attack), Err(CommandError::NotHere));
    let guard = person(&world, GUARD);
    let (place, site) = world.current_site(guard).unwrap();
    debug(&mut world, DebugCommand::Teleport { place, site }).unwrap();
    world.apply(Command::BeginFight { person: guard }).unwrap();
    let fight = world.fight.as_ref().unwrap();
    assert!(!fight.people.values().any(|other| *other == id));
}

/// One night in five, when nobody keeps watch, and never when somebody does.
#[test]
fn an_unwatched_captive_may_slip_away() {
    let mut fled = 0;
    let mut world = start();
    let id = take_townsman(&mut world);
    let home = world.person(id).unwrap().at;
    let to = world.neighbours(world.party_at)[0].0;
    let walked = Distance::ZERO;
    world.apply(Command::WalkRoad { to, walked }).unwrap();
    world.apply(Command::MakeCamp).unwrap();
    let player = world.player_id().unwrap();
    let nights = 200;
    for night in 0..nights {
        let mut world = world.clone();
        world.game_seed = Some(night);
        let wood = Item::supply(ItemType::Wood, 5);
        let sheet = world.people[player.index()].sheet.as_mut().unwrap();
        sheet.carry(wood);
        let mut watched = world.clone();
        let watcher = Some(player);
        watched.apply(Command::SetWatch { watcher }).unwrap();
        watched.apply(Command::Rest).unwrap();
        assert_eq!(watched.captives(), [id]);
        assert_eq!(attitude(&watched, id), attitude(&world, id) + NIGHT_REGARD);
        let events = world.apply(Command::Rest).unwrap();
        if world.captives().is_empty() {
            assert_eq!(how_it_ended(&events), [CaptiveEnd::SlippedAway]);
            assert_eq!(world.person(id).unwrap().at, home);
            fled += 1;
        }
    }
    assert!((25..=55).contains(&fled), "{fled} of {nights}");
}

#[test]
fn let_go_they_think_better_of_the_player() {
    let mut world = start();
    let id = take_townsman(&mut world);
    let before = attitude(&world, id);
    let events = deal(&mut world, id, CaptiveDeal::Release).unwrap();
    assert_eq!(how_it_ended(&events), [CaptiveEnd::Released]);
    assert_eq!(attitude(&world, id), before + RELEASE_REGARD);
    assert!(world.person(id).unwrap().homeward.is_some());
    let told = |event: &&Event| matches!(event, Event::TaleStarted { .. });
    assert_eq!(events.iter().filter(told).count(), 1);
    assert_eq!(world.tales.last().unwrap().tone, Tone::Honoured);
    let again = deal(&mut world, id, CaptiveDeal::Release);
    assert_eq!(again, Err(CommandError::NotACaptive));
}

#[test]
fn one_who_thinks_well_of_the_player_joins() {
    let mut world = start();
    let id = take_townsman(&mut world);
    set_attitude(&mut world, id, JOINS_AT - 1);
    assert_eq!(
        deal(&mut world, id, CaptiveDeal::Recruit),
        Err(CommandError::NotRecruitable)
    );
    set_attitude(&mut world, id, JOINS_AT);
    deal(&mut world, id, CaptiveDeal::Recruit).unwrap();
    assert!(world.captives().is_empty() && world.person(id).unwrap().in_party);
}

/// Harming a bandit is no crime in a fight. Bound, they are anyone.
#[test]
fn killing_a_captive_is_murder_even_a_robber() {
    let mut world = beaten_robbers();
    let id = capture_all(&mut world)[0];
    assert!(world.crimes.is_empty());
    // The first time only warns.
    let events = deal(&mut world, id, CaptiveDeal::Kill).unwrap();
    assert!(matches!(events[..], [Event::GraveActWarned { .. }]));
    assert!(world.captives().contains(&id) && world.crimes.is_empty());
    assert_eq!(world.favor.standing(Beyond::Phionyx), 0);
    deal(&mut world, id, CaptiveDeal::Kill).unwrap();
    assert!(world.crimes.iter().any(|crime| crime.kind == "murder"));
    assert_eq!(world.favor.standing(Beyond::Phionyx), -1);
    assert!(world.person(id).unwrap().dead && !world.captives().contains(&id));
}

#[test]
fn the_law_pays_for_a_robber_and_lets_the_others_go() {
    let mut world = beaten_robbers();
    let robber = capture_all(&mut world)[0];
    let guard = person(&world, GUARD);
    let county = world.people[guard.index()]
        .sheet
        .as_ref()
        .unwrap()
        .primary
        .clone();
    let hostility = |world: &World| world.base_hostility_toward(&county, &FactionId::PLAYER);
    let (purse, before) = (world.party_purse(), hostility(&world));
    let events = give_up(&mut world, guard, false);
    let given = CaptiveEnd::HandedOver {
        to: guard,
        copper: 20,
    };
    assert_eq!(how_it_ended(&events), [given]);
    assert_eq!(world.party_purse(), purse + 20);
    assert_eq!(hostility(&world), before.saturating_sub(ROBBER_GOODWILL));
    assert!(!world.bands[0].people.contains(&robber));
    assert!(world.crimes.is_empty());

    let mut world = start();
    let id = take_townsman(&mut world);
    let purse = world.party_purse();
    give_up(&mut world, guard, false);
    assert_eq!(world.party_purse(), purse);
    assert!(world.captives().is_empty() && !world.person(id).unwrap().dead);
    let took = |c: &varif_core::CrimeRecord| c.kind == "assault" && c.victim == Some(id);
    assert!(
        world.crimes.iter().any(took),
        "you are the one who took them"
    );
}

#[test]
fn their_own_people_pay_and_remember_it() {
    // One of a Line, and one of no Line.
    for line in [true, false] {
        let mut world = start();
        let pairs = kin(&world, line);
        let (id, payer, faction) = pairs.expect("two of one faction");
        take(&mut world, id).unwrap();
        let hostility = |world: &World| world.base_hostility_toward(&faction, &FactionId::PLAYER);
        let (purse, before) = (world.party_purse(), hostility(&world));
        let copper = if line { 400 } else { 200 };
        let events = give_up(&mut world, payer, true);
        let paid = CaptiveEnd::Ransomed { by: payer, copper };
        assert_eq!(how_it_ended(&events), [paid]);
        assert_eq!(world.party_purse(), purse + copper);
        assert_eq!(hostility(&world), before + RANSOM_REMEMBERED);
    }
}

/// Two adults of one faction who would talk, a Line's or not.
fn kin(world: &World, line: bool) -> Option<(PersonId, PersonId, FactionId)> {
    let of = |id: PersonId| world.person(id).unwrap().sheet.as_ref().unwrap();
    let is_line = |f: &FactionId| {
        let kind = world.faction(f).unwrap().kind;
        kind == varif_core::FactionKind::Line
    };
    let ids: Vec<PersonId> = (0..world.people.len() as u32)
        .map(PersonId)
        .filter(|id| {
            let person = world.person(*id).unwrap();
            let open = person.sheet.as_ref().is_some_and(|sheet| {
                sheet.age >= 18 && sheet.secondary.is_empty() && is_line(&sheet.primary) == line
            });
            open && !person.in_party && world.current_site(*id).is_some()
        })
        .collect();
    ids.iter().find_map(|a| {
        let faction = &of(*a).primary;
        let payer = ids
            .iter()
            .find(|b| *b != a && of(**b).primary == *faction)?;
        Some((*a, *payer, faction.clone()))
    })
}
