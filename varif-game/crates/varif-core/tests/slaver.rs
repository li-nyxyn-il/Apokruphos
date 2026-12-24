//! Selling a captive: said to a slaver and nowhere else, what it costs, and
//! having them back.

use varif_core::slaver::{
    BUY_BACK_DAYS, KEEP_IN_BONDAGE, LEAVES_UNDER, SALE_LINE_GOLD, SALE_REGARD, SALE_SILVER,
};
use varif_core::{
    load_world_with_quests, read_quests_dir, stand_before, Beyond, Command, CommandError,
    DebugCommand, Event, FactionId, FactionKind, GameSave, ItemType, Outcome, PersonId,
    TerrainEdits, Tone, World, MINUTES_PER_DAY,
};

mod common;

const SLAVER: &str = "slaver-river-road";
const TOWNSMAN: &str = "stablehand-maphlia-leukes";
const OF_A_LINE: &str = "haskel";
const SALT: &str = "sthepenhall-salt-suspicion";

fn start() -> World {
    let factions = include_str!("../../../data/factions.ron");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/quests");
    let quests = read_quests_dir(&dir).unwrap();
    let people = common::people();
    let world = load_world_with_quests(common::FIRST_LEG, Some(factions), &people, &quests);
    let mut world = world.unwrap();
    common::without_encounters(&mut world);
    world
}

fn debug(world: &mut World, command: DebugCommand) -> Vec<Event> {
    world.apply(Command::Debug(command)).unwrap()
}

fn person(world: &World, key: &str) -> PersonId {
    world.person_by_key(key).unwrap()
}

/// Before the slaver, with `key` bound beside the party.
fn with_captive(world: &mut World, key: &str) -> PersonId {
    let id = person(world, key);
    debug(world, DebugCommand::TakeCaptive { person: id });
    go_to_slaver(world);
    id
}

fn go_to_slaver(world: &mut World) {
    let slaver = person(world, SLAVER);
    stand_before(world, slaver);
    let talk = Command::Interact { person: slaver };
    world.apply(talk).unwrap();
}

/// The line that begins with `start`, of those the player can say.
fn line(world: &World, start: &str) -> Option<usize> {
    let lines = world.dialogue_options(person(world, SLAVER));
    lines.iter().position(|line| line.text.starts_with(start))
}

fn say(world: &mut World, line: usize) -> Vec<Event> {
    world.apply(Command::Say { line }).unwrap()
}

/// Says it, and says it again when asked.
fn sell(world: &mut World) -> Vec<Event> {
    let at = line(world, "Take ").expect("the slaver would take them");
    let warned = say(world, at);
    assert!(
        matches!(&warned[..], [Event::GraveActWarned { act }] if act == KEEP_IN_BONDAGE),
        "{warned:?}"
    );
    say(world, 0)
}

fn worth(coin: ItemType, n: u32) -> u32 {
    coin.coin_value().unwrap() * n
}

fn attitude(world: &World, id: PersonId) -> u32 {
    world.standing(id).unwrap().attitude
}

/// Finds them nowhere, at any hour of the next two days.
fn is_nowhere(world: &World, id: PersonId) -> bool {
    let person = world.person(id).unwrap();
    let now = world.absolute_minute();
    let at_any_hour = |hour: u64| world.npc_position_at(id, now + hour * 60).is_none();
    world.current_site_of(person).is_none() && (0..48u64).all(at_any_hour)
}

#[test]
fn a_captive_is_sold_in_a_talk() {
    let mut world = start();
    let id = with_captive(&mut world, TOWNSMAN);
    let donold = person(&world, "donold");
    let (purse, regard) = (world.party_purse(), attitude(&world, donold));
    let tales = world.tales.len();
    let county = FactionId::new("county-sthepenhall");
    let county_now = world.base_hostility_toward(&county, &FactionId::PLAYER);

    // Warned, the player can think better of it.
    let mut spared = world.clone();
    let at = line(&spared, "Take ").unwrap();
    say(&mut spared, at);
    say(&mut spared, 1);
    assert!(spared.captives().contains(&id) && spared.party_purse() == purse);

    sell(&mut world);
    let price = worth(ItemType::Silver, SALE_SILVER);
    assert_eq!(world.party_purse(), purse + price);
    assert!(world.captives().is_empty() && !world.person(id).unwrap().dead);
    assert!(is_nowhere(&world, id));
    assert_eq!(attitude(&world, donold), regard - SALE_REGARD);
    assert_eq!(world.favor.standing(Beyond::Jhaspyr), -1);
    let [tale] = &world.tales[tales..] else {
        panic!("one tale: {:?}", world.tales);
    };
    assert_eq!((tale.tone, tale.size), (Tone::Feared, 2));

    // Their own people hold it as an assault, and the county does not.
    let held = world.crimes.iter().filter(|c| c.victim == Some(id));
    let held: Vec<_> = held.map(|c| (c.faction.clone(), c.weight)).collect();
    assert_eq!(held, [(FactionId::new("ecumenci"), 8)]);
    let county_after = world.base_hostility_toward(&county, &FactionId::PLAYER);
    assert_eq!(county_after, county_now);
    let at = world.party_at;
    assert!(!world.is_wanted_at(at), "{:?}", world.crimes);
}

/// Dearer, and worse: all the Neck hears of it.
#[test]
fn one_of_a_line_brings_gold_and_a_greater_tale() {
    let mut world = start();
    let id = with_captive(&mut world, OF_A_LINE);
    let purse = world.party_purse();
    sell(&mut world);
    let price = worth(ItemType::Gold, SALE_LINE_GOLD);
    assert_eq!(world.party_purse(), purse + price);
    assert_eq!(world.tales.last().unwrap().size, 3);
    let held = world.crimes.iter().filter(|c| c.victim == Some(id));
    let kinds = held.map(|c| world.faction(&c.faction).unwrap().kind);
    assert_eq!(kinds.collect::<Vec<_>>(), [FactionKind::Line]);
}

#[test]
fn a_companion_who_thinks_little_of_it_leaves_that_night() {
    for (index, stays) in [(LEAVES_UNDER, true), (LEAVES_UNDER - 1, false)] {
        let mut world = start();
        let donold = person(&world, "donold");
        let set = Command::SetAttitude {
            person: donold,
            index,
        };
        world.apply(set).unwrap();
        with_captive(&mut world, TOWNSMAN);
        sell(&mut world);
        world.apply(Command::EndConversation).unwrap();
        assert!(world.person(donold).unwrap().in_party, "not before night");
        let here = world.place(world.party_at).unwrap();
        let inn = here.find_site("inn").unwrap();
        world.apply(Command::Walk { to: inn }).unwrap();
        let events = world.apply(Command::Sleep).unwrap();
        assert_eq!(world.person(donold).unwrap().in_party, stays);
        let left = Event::WalkedOut {
            person: donold,
            cause: None,
        };
        assert_eq!(events.contains(&left), !stays);
        // Once, and not every night after.
        assert!(!world.person(donold).unwrap().leaving);
    }
}

#[test]
fn they_can_be_had_back_for_ten_days_at_twice_the_price() {
    let mut world = start();
    let id = with_captive(&mut world, TOWNSMAN);
    let home = {
        let before = start();
        before.current_site_of(before.person(id).unwrap())
    };
    sell(&mut world);
    let price = 2 * worth(ItemType::Silver, SALE_SILVER);
    assert_eq!(line(&world, "I want "), None, "with half the price");
    let coins = varif_core::Item::supply(ItemType::Gold, 1);
    let player = world.player_id().unwrap();
    let sheet = world.people[player.index()].sheet.as_mut().unwrap();
    sheet.carry(coins);

    let mut late = world.clone();
    let purse = world.party_purse();
    let at = line(&world, "I want ").unwrap();
    say(&mut world, at);
    assert_eq!(world.party_purse(), purse - price);
    let back = world.person(id).unwrap();
    assert!(back.sold.is_none() && back.captive.is_none() && !back.in_party);
    world.apply(Command::EndConversation).unwrap();
    world.apply(Command::Wait { hours: 24 }).unwrap();
    assert_eq!(world.current_site_of(world.person(id).unwrap()), home);
    assert_eq!(line(&world, "I want "), None);

    late.apply(Command::EndConversation).unwrap();
    let minutes = BUY_BACK_DAYS * MINUTES_PER_DAY;
    debug(&mut late, DebugCommand::AdvanceMinutes { minutes });
    go_to_slaver(&mut late);
    assert_eq!(line(&late, "I want "), None);
    assert!(is_nowhere(&late, id) && !late.person(id).unwrap().dead);
}

/// A quest closes for someone sold as it does for the dead, and goes on from
/// the same stage when they are back.
#[test]
fn a_quest_closes_without_them_and_goes_on_with_them() {
    let mut world = start();
    let stage = Command::SetQuestStage {
        quest: SALT.into(),
        stage: "asked".into(),
    };
    world.apply(stage).unwrap();
    let ishvael = person(&world, "ishvael");
    let topics = |world: &World| world.topics_of(ishvael).len();
    let before = topics(&world);
    with_captive(&mut world, "ishvael");
    sell(&mut world);
    let state = world.quest_state(SALT).unwrap();
    assert_eq!(state.outcome, Some(Outcome::Failed));
    assert!(topics(&world) < before);
    let last = |world: &World| world.journal.last().unwrap().text.clone();
    assert!(last(&world).contains("was sold"), "{}", last(&world));

    let save = GameSave::new(&world, None, &TerrainEdits::default());
    let text = save.to_ron().unwrap();
    assert_eq!(GameSave::from_ron(&text).unwrap().world, world);

    let player = world.player_id().unwrap();
    let sheet = world.people[player.index()].sheet.as_mut().unwrap();
    sheet.carry(varif_core::Item::supply(ItemType::Gold, 5));
    let at = line(&world, "I want ").unwrap();
    say(&mut world, at);
    let state = world.quest_state(SALT).unwrap();
    assert_eq!((state.stage.as_str(), &state.outcome), ("asked", &None));
    assert_eq!(topics(&world), before);
}

/// Nobody but a captive, and nobody but to a slaver. Felydian is never lost.
#[test]
fn nobody_else_can_be_sold() {
    let mut world = start();
    go_to_slaver(&mut world);
    assert_eq!(line(&world, "Take "), None, "with nobody bound");
    let slaver = person(&world, SLAVER);
    let mut everyone = (0..world.people.len() as u32).map(PersonId);
    assert!(everyone.all(|id| world.sale_price(slaver, id).is_none()));

    let mut world = start();
    let felydian = with_captive(&mut world, "felydian-reilgyn");
    assert_eq!(line(&world, "Take "), None);
    assert!(world.captives().contains(&felydian));

    let mut world = start();
    let id = with_captive(&mut world, TOWNSMAN);
    let everyone = (0..world.people.len() as u32).map(PersonId);
    let buyers: Vec<_> = everyone
        .filter(|to| world.sale_price(*to, id).is_some())
        .collect();
    assert_eq!(buyers, [slaver]);
    let young = world.people[id.index()].sheet.as_mut().unwrap();
    young.age = 17;
    assert_eq!(world.sale_price(slaver, id), None);

    let bound = Command::Debug(DebugCommand::TakeCaptive { person: slaver });
    assert!(start().apply(bound).is_ok(), "a slaver is a person too");
}

/// People are never goods: no pack, stall or price list ever names one.
#[test]
fn no_list_of_goods_shows_a_person() {
    let mut world = start();
    let id = with_captive(&mut world, TOWNSMAN);
    assert!(line(&world, "Show me what you have").is_none());
    let name = world.person(id).unwrap().name.clone();
    let pack = world.party_pack();
    sell(&mut world);
    let goods = |pack: Vec<varif_core::Packed>| {
        let coin = |name: &str| {
            ["Copper", "Silver", "Gold"]
                .iter()
                .any(|c| name.contains(c))
        };
        let names = pack.into_iter().map(|packed| packed.name);
        names.filter(|name| !coin(name)).collect::<Vec<_>>()
    };
    assert_eq!(goods(world.party_pack()), goods(pack));
    let names: Vec<_> = world.people.iter().map(|p| p.name.as_str()).collect();
    for good in &varif_core::trade::trade_book().goods {
        assert!(!names.contains(&good.item.name.as_str()) && good.item.name != name);
    }
}

/// Sold already, nobody can bind, sell or kill them a second time.
#[test]
fn someone_sold_is_out_of_the_partys_hands() {
    let mut world = start();
    let id = person(&world, TOWNSMAN);
    debug(&mut world, DebugCommand::Sell { person: id });
    let again = Command::Debug(DebugCommand::Sell { person: id });
    assert_eq!(world.apply(again), Err(CommandError::OutOfReach));
    assert_eq!(world.can_take_captive(id), Err(CommandError::OutOfReach));
    debug(&mut world, DebugCommand::JoinParty { person: id });
    let person = world.person(id).unwrap();
    assert!(person.sold.is_none() && person.in_party && !person.out_of_sight);
}
