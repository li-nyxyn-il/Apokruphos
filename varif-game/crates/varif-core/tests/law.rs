//! Arrest and courts (Death and Capture, S4): the stop at the gate, what
//! the law asks for each crime, and what closes one.

use varif_core::captivity::CaptorKind;
use varif_core::combat::{Fate, Weapon};
use varif_core::law::{ESCAPED_THE_LAW, WANTED_AT};
use varif_core::{
    load_world_with, CaptiveChoice, Command, CommandError, CrimeReport, CrimeStatus, DebugCommand,
    Distance, Event, FactionId, Freedom, GameSave, Item, ItemType, LawChoice, PersonId, PlaceId,
    RoleId, TerrainEdits, World,
};

mod common;

const FACTIONS: &str = include_str!("../../../data/factions.ron");
const SILVER: u32 = 20;

/// A blood price in silver and days for each kind of crime.
const PRICES: [(&str, u32, u32); 4] = [
    ("trespass", 2, 1),
    ("theft", 4, 2),
    ("assault", 8, 4),
    ("murder", 20, 10),
];

/// The party in Sthepenhall, with an empty purse.
fn start() -> World {
    let mut world = load_world_with(common::FIRST_LEG, Some(FACTIONS), &common::people()).unwrap();
    common::without_encounters(&mut world);
    set_purse(&mut world, 0);
    let sthepenhall = place(&world, "sthepenhall");
    teleport(&mut world, sthepenhall);
    world
}

fn place(world: &World, key: &str) -> PlaceId {
    world.find_place(key).unwrap()
}

fn person(world: &World, key: &str) -> PersonId {
    world.person_by_key(key).unwrap()
}

fn teleport(world: &mut World, place: PlaceId) {
    let go = DebugCommand::Teleport { place, site: None };
    world.apply(Command::Debug(go)).unwrap();
}

/// The party has this much copper and no more.
fn set_purse(world: &mut World, copper: u32) {
    for person in world.people.iter_mut().filter(|p| p.in_party) {
        if let Some(sheet) = person.sheet.as_mut() {
            for coin in ItemType::COINS {
                sheet.take(coin, u32::MAX);
            }
            if copper > 0 && matches!(sheet.role, varif_core::Role::Player) {
                sheet.carry(Item::supply(ItemType::Copper, copper));
            }
        }
    }
}

fn commit(world: &mut World, kind: &str, victim: Option<PersonId>) {
    let report = CrimeReport {
        kind: kind.to_string(),
        offender: world.player_id().unwrap(),
        victim,
        place: Some(world.party_at),
    };
    world.apply(Command::RecordCrime(report)).unwrap();
}

/// Someone of no office, whose own factions write a crime down as well as
/// the county.
fn nobody_much(world: &World) -> PersonId {
    person(world, "stablehand-maphlia-leukes")
}

/// Out of the gate and in again.
fn go_out_and_in(world: &mut World) -> Vec<Event> {
    // The road by the East Gate.
    let to = world.find_place("pheo").unwrap();
    let walked = Distance::ZERO;
    world.apply(Command::WalkRoad { to, walked }).unwrap();
    turn_around(world)
}

/// Back in at the gate the party has just left by.
fn turn_around(world: &mut World) -> Vec<Event> {
    let journey = world.journey.expect("on the road");
    let (to, walked) = (journey.from, journey.length);
    let events = world.apply(Command::WalkRoad { to, walked }).unwrap();
    assert_eq!((world.party_at, world.journey), (to, None));
    events
}

fn stopped(events: &[Event]) -> bool {
    let stop = |e: &Event| matches!(e, Event::StoppedByGuards { .. });
    events.iter().any(stop)
}

fn answer(world: &mut World, choice: LawChoice) -> Result<Vec<Event>, CommandError> {
    world.apply(Command::AnswerGuards(choice))
}

fn all_paid(world: &World) -> bool {
    let paid = world.crimes.iter().all(|c| c.status == CrimeStatus::Paid);
    paid && !world.crimes.is_empty()
}

fn wait_until_free(world: &mut World) -> (u64, Freedom) {
    let from = world.absolute_minute();
    for _ in 0..12 {
        let events = world.apply(Command::Captive(CaptiveChoice::Wait)).unwrap();
        for event in events {
            if let Event::Freed { how } = event {
                return (world.absolute_minute() - from, how);
            }
        }
    }
    panic!("still held after twelve waits");
}

/// Every crime is answered both ways, at a gate and in a talk, and leaves
/// no grievance.
#[test]
fn each_crime_is_paid_for_or_served() {
    for (kind, silver, days) in PRICES {
        let mut wanted = start();
        let victim = nobody_much(&wanted);
        commit(&mut wanted, kind, Some(victim));
        let town = wanted.party_at;
        let full = wanted.sentence_at(town).unwrap();
        assert_eq!((full.copper, full.days), (Some(silver * SILVER), days));
        assert_eq!(full.crimes.len(), wanted.crimes.len(), "every book");
        let factions: Vec<FactionId> = wanted.crimes.iter().map(|c| c.faction.clone()).collect();
        assert!(factions.len() > 1);
        let quiet = |world: &World| {
            for faction in &factions {
                assert_eq!(world.own_grievance(faction, &FactionId::PLAYER), 0);
            }
        };

        // A talk with a magistrate halves it, either way.
        let judge = person(&wanted, "corin-hall");
        for pay in [true, false] {
            let mut world = wanted.clone();
            set_purse(&mut world, 10_000);
            let before = world.party_purse();
            stand_with(&mut world, judge);
            world.apply(Command::Interact { person: judge }).unwrap();
            say(
                &mut world,
                if pay {
                    "I will pay"
                } else {
                    "I give myself up"
                },
            );
            if pay {
                assert_eq!(before - world.party_purse(), silver * SILVER / 2);
                assert!(!world.is_held());
            } else {
                let half = u64::from(days.div_ceil(2)) * 24 * 60;
                assert_eq!(wait_until_free(&mut world), (half, Freedom::Served));
                assert_eq!(world.party_purse(), before, "all of it given back");
            }
            assert!(all_paid(&world), "{kind}");
            quiet(&world);
        }

        // One trespass is not worth a stop.
        if kind == "trespass" {
            continue;
        }
        let events = go_out_and_in(&mut wanted);
        assert!(stopped(&events) && wanted.is_stopped(), "{kind}");
        let mut pays = wanted.clone();
        assert_eq!(
            answer(&mut pays, LawChoice::Pay),
            Err(CommandError::CannotAfford)
        );
        set_purse(&mut pays, silver * SILVER);
        answer(&mut pays, LawChoice::Pay).unwrap();
        assert_eq!(pays.party_purse(), 0);
        assert!(all_paid(&pays) && !pays.is_stopped() && !pays.is_held());
        quiet(&pays);

        // An empty purse still has a way through.
        let mut serves = wanted.clone();
        answer(&mut serves, LawChoice::GiveUp).unwrap();
        assert!(serves.is_held() && !serves.is_stopped());
        let (minutes, how) = wait_until_free(&mut serves);
        assert_eq!(how, Freedom::Served);
        assert_eq!(minutes, u64::from(days.div_ceil(2)) * 24 * 60);
        assert!(all_paid(&serves));
        quiet(&serves);
        // Nobody is arrested twice for one crime.
        assert!(!stopped(&go_out_and_in(&mut serves)));
    }
}

/// Puts the party beside someone, wherever they are now.
fn stand_with(world: &mut World, id: PersonId) {
    let (place, site) = world
        .current_site_of(world.person(id).unwrap())
        .expect("they are somewhere");
    let go = DebugCommand::Teleport { place, site };
    world.apply(Command::Debug(go)).unwrap();
}

fn say(world: &mut World, start: &str) -> Vec<Event> {
    let id = world.conversation.unwrap();
    let lines: Vec<String> = world
        .dialogue_options(id)
        .into_iter()
        .map(|o| o.text)
        .collect();
    let line = lines.iter().position(|text| text.contains(start));
    let line = line.unwrap_or_else(|| panic!("no {start:?} among {lines:?}"));
    world.apply(Command::Say { line }).unwrap()
}

/// While the guards wait, nothing else happens. Turning back puts the party
/// on the road it came by, and coming in again meets them again.
#[test]
fn the_guards_want_an_answer_first() {
    let mut world = start();
    let victim = nobody_much(&world);
    commit(&mut world, "theft", Some(victim));
    let town = world.party_at;
    go_out_and_in(&mut world);
    for other in [
        Command::Wait { hours: 1 },
        Command::MakeCamp,
        Command::Interact { person: victim },
        Command::Captive(CaptiveChoice::Wait),
    ] {
        assert_eq!(world.apply(other), Err(CommandError::Stopped));
    }
    // A save made there still has them waiting.
    let text = GameSave::new(&world, None, &TerrainEdits::default());
    let text = text.to_ron().unwrap();
    assert_eq!(GameSave::from_ron(&text).unwrap().world, world);

    answer(&mut world, LawChoice::TurnBack).unwrap();
    let journey = world.journey.expect("on the road again");
    assert_eq!(journey.from, town);
    assert!(!world.is_stopped());
    assert!(stopped(&turn_around(&mut world)));

    // Pardoned, they have nothing to ask.
    let pardon = Command::Debug(DebugCommand::PardonAllCrimes);
    world.apply(pardon).unwrap();
    assert!(!world.is_stopped());
    world.apply(Command::Wait { hours: 1 }).unwrap();
}

/// A fight at the gate: beaten, the player is held for the whole
/// sentence. Winning, they are in.
#[test]
fn a_fight_at_the_gate_settles_who_goes_in() {
    let mut wanted = start();
    let victim = nobody_much(&wanted);
    commit(&mut wanted, "theft", Some(victim));
    go_out_and_in(&mut wanted);

    let mut loses = wanted.clone();
    for person in loses.people.iter_mut().filter(|p| p.in_party) {
        person.sheet.as_mut().unwrap().health = 1;
    }
    answer(&mut loses, LawChoice::Fight).unwrap();
    // Bare hands on both sides, so nobody keeps away from a sword.
    let fight = &mut loses.fight.as_mut().unwrap().fight;
    for fighter in fight.fighters.values_mut() {
        fighter.weapon = Weapon::FISTS;
    }
    loses.apply(Command::AutoResolve).unwrap();
    assert!(loses.fight.is_none() && loses.stop.is_none());
    let held = loses.captivity.as_ref().expect("taken for the law");
    assert_eq!(held.kind, CaptorKind::Law);
    let sentence = held.sentence.as_ref().unwrap();
    // Beaten before a blow of theirs landed, so it is the theft alone, but
    // nothing of it is halved.
    assert_eq!((sentence.days, sentence.copper), (2, Some(4 * SILVER)));

    let mut wins = wanted;
    answer(&mut wins, LawChoice::Fight).unwrap();
    let guards: Vec<_> = wins
        .fight
        .as_ref()
        .unwrap()
        .people
        .clone()
        .into_iter()
        .collect();
    let fight = &mut wins.fight.as_mut().unwrap().fight;
    for (key, id) in guards {
        if !wins.people[id.index()].in_party {
            fight.fighters.get_mut(&key).unwrap().health = 1;
        }
    }
    for event in wins.apply(Command::AutoResolve).unwrap() {
        let Event::FatesDue { fighters } = event else {
            continue;
        };
        for fighter in fighters {
            let fate = Fate::Leave;
            let choose = Command::ChooseFate { fighter, fate };
            wins.apply(choose).unwrap();
        }
    }
    assert!(wins.fight.is_none() && wins.stop.is_none());
    assert!(wins.journey.is_none() && !wins.is_held(), "they are in");
    assert!(wins.is_wanted_at(wins.party_at), "and wanted still");
}

/// The price goes up with the victim's office. The head of a faction has no
/// price: the player can serve their days, once, and it stays in the books.
#[test]
fn an_office_costs_more_and_a_head_takes_a_pardon() {
    let mut world = start();
    let judge = person(&world, "corin-hall");
    commit(&mut world, "assault", Some(judge));
    let town = world.party_at;
    let sentence = world.sentence_at(town).unwrap();
    assert_eq!((sentence.copper, sentence.days), (Some(16 * SILVER), 8));

    let mut world = start();
    let county = FactionId::new("county-sthepenhall");
    let head = world.head_of(&county).unwrap();
    commit(&mut world, "murder", Some(head));
    let sentence = world.sentence_at(town).unwrap();
    assert_eq!((sentence.copper, sentence.days), (None, 10));
    go_out_and_in(&mut world);
    set_purse(&mut world, 100_000);
    let page = world.stop_page().unwrap();
    assert!(page.choices.iter().all(|c| !c.label.starts_with("Pay")));
    assert_eq!(
        answer(&mut world, LawChoice::Pay),
        Err(CommandError::NeedsPardon)
    );
    answer(&mut world, LawChoice::GiveUp).unwrap();
    assert!(world.ransom_offers().is_empty());
    let (_, how) = wait_until_free(&mut world);
    assert_eq!(how, Freedom::Served);
    assert!(world.crimes.iter().all(|c| c.status == CrimeStatus::Open));
    assert!(world.own_grievance(&county, &FactionId::PLAYER) > 0);
    assert!(!world.is_wanted_at(town), "the law has held them for it");
    assert!(!stopped(&go_out_and_in(&mut world)));
}

/// Nobody is held past ten days, whatever they did.
#[test]
fn a_long_list_is_still_ten_days() {
    let mut world = start();
    let victim = nobody_much(&world);
    for _ in 0..4 {
        commit(&mut world, "murder", Some(victim));
        world.apply(Command::Wait { hours: 1 }).unwrap();
    }
    let sentence = world.sentence_at(world.party_at).unwrap();
    assert_eq!((sentence.days, sentence.copper), (10, Some(80 * SILVER)));
}

/// Getting away keeps the crimes open and adds one, and the guards know.
#[test]
fn an_escape_is_one_more_crime() {
    let mut start = start();
    let victim = nobody_much(&start);
    commit(&mut start, "murder", Some(victim));
    let town = start.party_at;
    // The odds are 30 in 100, so one of these evenings goes well.
    let world = (0..40).find_map(|hours| {
        let mut world = start.clone();
        world.apply(Command::Wait { hours: hours + 1 }).unwrap();
        go_out_and_in(&mut world);
        answer(&mut world, LawChoice::GiveUp).unwrap();
        world
            .apply(Command::Captive(CaptiveChoice::Escape))
            .unwrap();
        (!world.is_held()).then_some(world)
    });
    let world = world.expect("an escape in forty");
    assert!(world.crimes.iter().any(|c| c.kind == ESCAPED_THE_LAW));
    assert!(world.crimes.iter().all(|c| c.status == CrimeStatus::Open));
    let sentence = world.sentence_at(town).unwrap();
    assert_eq!(sentence.copper, Some(24 * SILVER));
    assert!(world.is_wanted_at(town));
}

/// A captive of the law pays from the coins it is keeping for them, or has
/// a friend pay the price and owes it.
#[test]
fn the_price_can_be_paid_from_the_cell() {
    let mut world = start();
    let victim = nobody_much(&world);
    commit(&mut world, "assault", Some(victim));
    set_purse(&mut world, 500);
    go_out_and_in(&mut world);
    answer(&mut world, LawChoice::GiveUp).unwrap();
    assert_eq!(world.party_purse(), 0, "they hold the coins");
    assert_eq!(world.ransom_price(), 4 * SILVER);
    world.apply(Command::Captive(CaptiveChoice::Pay)).unwrap();
    assert!(!world.is_held() && all_paid(&world));
    assert_eq!(world.party_purse(), 500 - 4 * SILVER);
}

/// A friend's money answers for the crimes as well as the player's own.
#[test]
fn a_friend_can_pay_the_law() {
    let mut world = start();
    let victim = nobody_much(&world);
    commit(&mut world, "assault", Some(victim));
    for person in world.people.iter_mut().filter(|p| !p.in_party) {
        if let Some(varif_core::Role::Npc { attitude, .. }) =
            person.sheet.as_mut().map(|sheet| &mut sheet.role)
        {
            *attitude = 90;
        }
    }
    go_out_and_in(&mut world);
    answer(&mut world, LawChoice::GiveUp).unwrap();
    let friend = world
        .ransom_offers()
        .first()
        .expect("a friend")
        .from
        .clone();
    let send = CaptiveChoice::Ransom { from: friend };
    world.apply(Command::Captive(send)).unwrap();
    while world.is_held() {
        world.apply(Command::Captive(CaptiveChoice::Wait)).unwrap();
    }
    assert!(all_paid(&world));
}

/// A town answers for its own county, and not for the next. An old theft
/// no longer stops anyone, but can still be owned up to.
#[test]
fn the_law_looks_no_further_than_its_county() {
    let mut world = start();
    let victim = nobody_much(&world);
    commit(&mut world, "theft", Some(victim));
    let town = world.party_at;
    let falls = place(&world, "falls");
    assert!(world.is_wanted_at(town) && !world.is_wanted_at(falls));
    assert_eq!(world.sentence_at(falls), None);
    let old = world.sentence_at(town);
    for _ in 0..20 {
        world.apply(Command::Wait { hours: 24 }).unwrap();
    }
    assert!(!world.is_wanted_at(town), "faded under {WANTED_AT}");
    assert_eq!(world.sentence_at(town), old);
    // A companion lost on the road is a matter for their Line alone.
    let mut world = start();
    commit(&mut world, "lost", Some(victim));
    assert_eq!(world.sentence_at(town), None);
}

/// Each town the player can walk to has guards at every gate, in an office
/// of a county, and nowhere stops an honest party.
#[test]
fn every_gate_on_the_way_is_guarded() {
    let world = start();
    let guard = RoleId::new("guard");
    for key in ["sthepenhall", "falls", "yhlgrym", "atzhaim"] {
        let at = place(&world, key);
        for (i, site) in world.place(at).unwrap().sites.iter().enumerate() {
            if site.kind != varif_core::SiteKind::Gate {
                continue;
            }
            let here = Some((at, Some(varif_core::SiteId(i as u32))));
            let guards = world.people.iter().enumerate().filter(|(id, person)| {
                let sheet = person.sheet.as_ref().unwrap();
                world.current_site_of(person) == here
                    && world.has_role(PersonId(*id as u32), &sheet.primary, &guard)
            });
            assert!(guards.count() >= 2, "{key}: {}", site.name);
        }
    }
    let mut world = start();
    assert!(!stopped(&go_out_and_in(&mut world)));
}
