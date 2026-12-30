//! Hired hands, and bands under a captain (plan track T13): the same record
//! at four, forty and four hundred.

mod common;
use common::FIRST_LEG;
use std::sync::OnceLock;
use varif_core::bands::Band;
use varif_core::staying::{COLD, EXPOSURE, GOOD_NIGHT, HUNGER, PAYDAY, THIRST, UNPAID};
use varif_core::{
    load_world, parse_world_file, plan_camp, trade_book, week_wages, BandNews, Cause, Command,
    CommandError, DebugCommand, Event, GameMinutes, GameSave, Item, ItemType, PersonId, Reason,
    SiteId, SiteKind, Split, TerrainEdits, World, WorldGen, WorldMaps, BAND_WAITS_DAYS,
    LOOKING_FOR_WORK, TENT,
};

/// Hands and fighters: 4, 40 and 400 people.
const SIZES: [(u32, u32); 3] = [(1, 3), (10, 30), (100, 300)];

fn ground(world: &World) -> &'static WorldGen {
    static GROUND: OnceLock<WorldGen> = OnceLock::new();
    GROUND.get_or_init(|| {
        let maps = WorldMaps::from_parts(
            include_bytes!("../../../data/world/maps/height.png"),
            include_str!("../../../data/world/maps/height.ron"),
            include_bytes!("../../../data/world/maps/biome.png"),
            include_str!("../../../data/world/maps/biome.ron"),
            include_str!("../../../data/world/maps/biome_table.ron"),
        );
        let file = parse_world_file(FIRST_LEG).unwrap();
        WorldGen::new(world.game_seed(), &file, maps.unwrap())
    })
}

/// The player and Donold with empty packs, and Donold here for a bond, so
/// that nobody but the band is paid.
fn start() -> (World, PersonId) {
    let mut world = load_world(FIRST_LEG).expect("the first leg data should load");
    common::without_encounters(&mut world);
    for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
        sheet.inventory.clear();
    }
    let person = world.person_by_key("donold").unwrap();
    let reason = Some(Reason::Bond);
    debug(&mut world, DebugCommand::SetReason { person, reason });
    (world, person)
}

/// The same with this band under Donold.
fn banded((hands, fighters): (u32, u32)) -> (World, PersonId) {
    let (mut world, captain) = start();
    band(&mut world, captain, (hands, fighters));
    (world, captain)
}

fn band(world: &mut World, captain: PersonId, (hands, fighters): (u32, u32)) {
    debug(
        world,
        DebugCommand::SetBand {
            captain,
            hands,
            fighters,
        },
    );
}

/// Another follower, with nothing asked of the player.
fn friend(world: &mut World, regard: u32) -> PersonId {
    let mut friend = world
        .person(world.person_by_key("donold").unwrap())
        .unwrap()
        .clone();
    let id = PersonId(world.people.len() as u32);
    friend.key = format!("friend{}", id.0);
    friend.name = format!("Friend {}", id.0);
    world.people.push(friend);
    like(world, id, regard);
    id
}

fn like(world: &mut World, person: PersonId, index: u32) {
    world.apply(Command::SetAttitude { person, index }).unwrap();
}

fn debug(world: &mut World, command: DebugCommand) -> Vec<Event> {
    world.apply(Command::Debug(command)).unwrap()
}

fn give(world: &mut World, kind: ItemType, count: u32) {
    let person = world.player_id().unwrap();
    let item = Item::supply(kind, count);
    debug(world, DebugCommand::GiveItem { person, item });
}

fn the_band(world: &World) -> &Band {
    assert_eq!(world.hired_bands.len(), 1);
    &world.hired_bands[0]
}

fn spirits(world: &mut World, spirits: u32) {
    world.hired_bands[0].spirits = spirits;
}

/// Two hours out on the road to the falls, where a camp can be made.
fn on_the_road(world: &mut World) {
    let to = world.find_place("falls").unwrap();
    let time = GameMinutes::from_hours(2);
    world.apply(Command::Travel { to, time }).unwrap();
}

/// A night in camp on what there is, in however many tents.
fn night(world: &mut World) -> Vec<Event> {
    for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
        (sheet.health, sheet.fatigue) = (100, 100);
    }
    world.apply(Command::MakeCamp).unwrap();
    let events = world.apply(Command::Rest).unwrap();
    world.camped = false;
    world.camp = None;
    events
}

fn provision(world: &mut World) {
    debug(world, DebugCommand::Provision { days: 1 });
}

fn to_payday(world: &mut World) -> Vec<Event> {
    let mut events = Vec::new();
    loop {
        let minutes = 24 * 60;
        events.extend(debug(world, DebugCommand::AdvanceMinutes { minutes }));
        if world.date.weekday_name() == PAYDAY {
            return events;
        }
    }
}

fn news(events: &[Event]) -> Vec<BandNews> {
    let news = events.iter().filter_map(|event| match event {
        Event::BandLeaves(news) => Some(*news),
        _ => None,
    });
    news.collect()
}

/// They count for food, water, wood, tents and wagons as anybody does, and
/// not for the five.
#[test]
fn a_band_is_counted_wherever_people_are() {
    for size in SIZES {
        let (mut world, _) = banded(size);
        let people = size.0 + size.1 + 2;
        assert_eq!(world.company().people, people);
        assert_eq!((world.company().going, world.company().fighting), (2, 2));
        assert_eq!(world.mouths(), people);
        assert_eq!(world.seatless(), people.saturating_sub(6));
        // With seats for them all they eat no more than one each.
        provision(&mut world);
        on_the_road(&mut world);
        assert_eq!((world.seatless(), world.stores().rations), (0, people));
        let days = world.stores().food_days;
        assert_eq!(world.stores().water_days, days);
        assert_eq!(world.camp_needs().people, people);
        night(&mut world);
        assert_eq!(world.stores().food_days, days - 1);
        assert_eq!(world.stores().water_days, days - 1);
    }
}

/// Each of them has a seat of their own at a fire, and so has everyone with
/// a name.
#[test]
fn everyone_has_a_seat() {
    for size in SIZES {
        let (mut world, captain) = banded(size);
        provision(&mut world);
        on_the_road(&mut world);
        let layout = plan_camp(&world, ground(&world), None);
        let layout = layout.unwrap_or_else(|trouble| panic!("{size:?}: {trouble:?}"));
        world.apply(Command::PitchCamp { layout }).unwrap();
        let named = world.camp_seats();
        assert!(named.iter().any(|seat| seat.person == captain));
        let mut cells: Vec<_> = world.band_seats().iter().map(|&(at, _)| at).collect();
        assert_eq!(cells.len() as u32, size.0 + size.1);
        cells.extend(named.iter().map(|seat| seat.at));
        let all = cells.len();
        cells.sort();
        cells.dedup();
        assert_eq!(cells.len(), all, "two in one seat");
        // Theirs watch their own fires.
        assert_eq!(world.watchers_needed(), 1);
    }
}

/// They feel a good night and a bad one as much as anyone who is paid.
#[test]
fn spirits_follow_the_stores() {
    for size in SIZES {
        let (mut world, _) = banded(size);
        on_the_road(&mut world);
        let before = the_band(&world).spirits;
        provision(&mut world);
        let mut item = trade_book().good(TENT).unwrap().item.clone();
        item.count = 201;
        let person = world.player_id().unwrap();
        debug(&mut world, DebugCommand::GiveItem { person, item });
        night(&mut world);
        assert_eq!(the_band(&world).spirits, before + GOOD_NIGHT);
        for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
            sheet.inventory.clear();
        }
        spirits(&mut world, 60);
        night(&mut world);
        let hard = HUNGER + THIRST + COLD + EXPOSURE;
        assert_eq!(the_band(&world).spirits, 60 - hard);
    }
}

/// All they are owed each Seldyn, or nothing.
#[test]
fn a_band_is_paid_on_payday() {
    for size in SIZES {
        let (mut world, _) = banded(size);
        to_payday(&mut world);
        let week = week_wages(size.0, size.1);
        assert_eq!(world.wages(), week);
        let owed = the_band(&world).owed(world.date);
        assert!(the_band(&world).unpaid, "there was no coin");
        assert_eq!(the_band(&world).spirits, 60 - UNPAID);
        give(&mut world, ItemType::Copper, owed + week + 5);
        let events = to_payday(&mut world);
        let people = size.0 + size.1;
        let copper = owed + week;
        let paid = Event::WagesPaid { people, copper };
        // A part of a copper may be owed on top of the two weeks.
        let paid = events.contains(&paid)
            || events.contains(&Event::WagesPaid {
                people,
                copper: copper + 1,
            });
        assert!(paid, "{events:?}");
        assert!(!the_band(&world).unpaid);
        assert_eq!(the_band(&world).owed(world.date), 0);
    }
}

/// Unpaid, they say so, wait, and then a quarter of them goes each morning
/// until there is nobody. Mended, no more go.
#[test]
fn an_unpaid_band_melts_away() {
    for size in SIZES {
        let (mut world, captain) = banded(size);
        on_the_road(&mut world);
        world.hired_bands[0].unpaid = true;
        let all = size.0 + size.1;
        provision(&mut world);
        let said = BandNews {
            captain,
            gone: 0,
            left: all,
            cause: Some(Cause::Unpaid),
        };
        assert_eq!(news(&night(&mut world)), [said]);
        provision(&mut world);
        assert!(news(&night(&mut world)).is_empty(), "they wait");
        world.date = world.date.plus_days(BAND_WAITS_DAYS);
        provision(&mut world);
        let went = news(&night(&mut world));
        let gone = all.div_ceil(4);
        assert_eq!(went.len(), 1);
        assert_eq!((went[0].gone, went[0].left), (gone, all - gone));
        assert_eq!(the_band(&world).people(), all - gone);
        // As many of each kind as before, near enough.
        let fighters = the_band(&world).fighters;
        assert!(fighters.abs_diff(size.1 * (all - gone) / all) <= 1);

        let mut mended = world.clone();
        mended.hired_bands[0].unpaid = false;
        provision(&mut mended);
        assert!(news(&night(&mut mended)).is_empty());
        assert_eq!(the_band(&mended).people(), all - gone);
        assert_eq!(the_band(&mended).warned, None);

        for _ in 0..30 {
            provision(&mut world);
            night(&mut world);
        }
        assert!(world.hired_bands.is_empty());
        assert_eq!(world.company().people, 2);
    }
}

#[test]
fn a_worn_out_band_warns_too() {
    let (mut world, _) = banded((0, 4));
    on_the_road(&mut world);
    spirits(&mut world, 5);
    let told = news(&night(&mut world));
    assert_eq!(told[0].cause, Some(Cause::Spirits));
    assert_eq!(told[0].gone, 0);
}

/// When the captain dies or is sent away, whoever thinks best of the player
/// has the band, if it is in the mood to follow anyone.
#[test]
fn a_band_without_its_captain() {
    for size in SIZES {
        let (mut world, captain) = banded(size);
        friend(&mut world, 40);
        let best = friend(&mut world, 90);
        let people = size.0 + size.1;

        let mut dead = world.clone();
        dead.hired_bands[0].spirits = 65;
        let person = captain;
        let events = dead.apply(Command::Kill { person, by: None }).unwrap();
        assert!(events.contains(&Event::BandHandedOver { to: best, people }));
        assert_eq!(the_band(&dead).captain, best);
        // The death told on them.
        assert!(the_band(&dead).spirits < 65);

        let mut sent = world.clone();
        spirits(&mut sent, 30);
        let events = debug(&mut sent, DebugCommand::LeaveParty { person });
        let gone = news(&events);
        assert_eq!((gone[0].gone, gone[0].cause), (people, None));
        assert!(sent.hired_bands.is_empty());

        // With nobody left to lead them, they go however they feel.
        let (mut alone, captain) = banded(size);
        spirits(&mut alone, 100);
        debug(&mut alone, DebugCommand::LeaveParty { person: captain });
        assert!(alone.hired_bands.is_empty());
    }
}

/// They keep the camp the player leaves, eat its stores, warn whoever leads
/// them, and are back with the rest when the player is.
#[test]
fn a_band_stays_with_a_standing_camp() {
    for size in SIZES {
        let (mut world, captain) = banded(size);
        let people = size.0 + size.1;
        on_the_road(&mut world);
        provision(&mut world);
        world.apply(Command::MakeCamp).unwrap();
        give(&mut world, ItemType::Food, people * 5);
        give(&mut world, ItemType::Water, people * 5);
        let split = Split::ByHeads;
        let events = world.apply(Command::LeaveCamp { split }).unwrap();
        assert!(matches!(events[0], Event::CampLeft { people: n, .. } if n == people));
        assert_eq!(world.company().people, 2);
        assert_eq!((world.banded(false), world.banded(true)), (0, people));
        assert!(the_band(&world).at_camp);
        let days = world.camp_stores().unwrap().food_days;
        let minutes = 24 * 60;
        debug(&mut world, DebugCommand::AdvanceMinutes { minutes });
        assert_eq!(world.camp_stores().unwrap().food_days, days - 1);

        // Hungry for long enough, some of them go.
        let mut left = world.clone();
        for _ in 0..12 {
            debug(&mut left, DebugCommand::AdvanceMinutes { minutes });
        }
        assert!(left.banded(true) < people);

        let events = world.apply(Command::JoinCamp).unwrap();
        assert!(events
            .iter()
            .any(|e| matches!(e, Event::CampJoined { people: n, .. } if *n == people)));
        assert!(!the_band(&world).at_camp);
        assert_eq!(the_band(&world).captain, captain);
        assert_eq!(world.company().people, people + 2);

        // What became of them is told once, whatever it came to.
        let lost = people - left.banded(true);
        let told = news(&left.apply(Command::JoinCamp).unwrap());
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].gone, lost);
    }
}

/// At an inn, up to so many of each in a week.
#[test]
fn hands_are_hired_at_an_inn() {
    let (mut world, captain) = start();
    let hire = |hands, fighters| Command::Hire {
        captain,
        hands,
        fighters,
    };
    world.party_site = None;
    assert_eq!(world.for_hire(), None);
    assert_eq!(world.apply(hire(1, 0)), Err(CommandError::NobodyToHire));
    at_an_inn(&mut world);
    assert_eq!(world.for_hire(), Some((LOOKING_FOR_WORK, LOOKING_FOR_WORK)));
    let labels = |world: &World| -> Vec<String> {
        let page = world.company_page().unwrap();
        page.choices.into_iter().map(|c| c.label).collect()
    };
    let name = &world.person(captain).unwrap().name;
    let label = format!("Hire a guard, under {name}");
    assert!(labels(&world).contains(&label), "{:?}", labels(&world));
    world.apply(hire(1, 0)).unwrap();
    world.apply(hire(0, LOOKING_FOR_WORK)).unwrap();
    assert_eq!(the_band(&world).people(), 1 + LOOKING_FOR_WORK);
    assert_eq!(world.for_hire(), Some((LOOKING_FOR_WORK - 1, 0)));
    assert_eq!(world.apply(hire(0, 1)), Err(CommandError::NobodyToHire));
    let nobody = world.player_id().unwrap();
    let under = Command::Hire {
        captain: nobody,
        hands: 1,
        fighters: 0,
    };
    assert_eq!(world.apply(under), Err(CommandError::NotFollowing));
    // Others are looking a week later.
    world.date = world.date.plus_days(7);
    assert_eq!(world.for_hire(), Some((LOOKING_FOR_WORK, LOOKING_FOR_WORK)));

    // Everything the page offers can be done.
    friend(&mut world, 50);
    for choice in world.company_page().unwrap().choices {
        if choice.why_not.is_none() {
            let mut tried = world.clone();
            let done = tried.apply(choice.command.clone());
            assert!(done.is_ok(), "{}: {done:?}", choice.label);
        }
    }
}

fn at_an_inn(world: &mut World) {
    let place = world.place(world.party_at).unwrap();
    let mut sites = place.sites.iter();
    let site = sites.position(|site| site.kind == SiteKind::Inn);
    let site = site.expect("the first town has an inn");
    world.party_site = Some(SiteId(site as u32));
}

/// Two bands under one captain are one, neither gaining nor losing by it.
#[test]
fn a_band_is_handed_over() {
    let (mut world, from) = banded((0, 30));
    let to = friend(&mut world, 50);
    band(&mut world, to, (10, 0));
    world.hired_bands[0].spirits = 80;
    world.hired_bands[1].spirits = 40;
    world.date = world.date.plus_days(7);
    let owed: u32 = (world.hired_bands.iter())
        .map(|band| band.owed(world.date))
        .sum();
    world.apply(Command::HandBandOver { from, to }).unwrap();
    let one = the_band(&world);
    assert_eq!((one.captain, one.hands, one.fighters), (to, 10, 30));
    assert_eq!(one.spirits, 70);
    assert_eq!(one.owed(world.date), owed);
    let gone = world.apply(Command::HandBandOver { from, to });
    assert_eq!(gone, Err(CommandError::NoBand));
}

#[test]
fn a_band_can_be_let_go() {
    let (mut world, captain) = banded((2, 2));
    world.date = world.date.plus_days(7);
    let owed = the_band(&world).owed(world.date);
    give(&mut world, ItemType::Copper, owed + 3);
    let events = world.apply(Command::LetBandGo { captain }).unwrap();
    assert_eq!(events[0], Event::BandLetGo { captain, people: 4 });
    assert_eq!(world.party_purse(), 3);
    assert!(world.hired_bands.is_empty());
    let again = world.apply(Command::LetBandGo { captain });
    assert_eq!(again, Err(CommandError::NoBand));
}

/// Four hundred are kept as briefly as four, and come back as they were.
#[test]
fn a_save_keeps_a_band() {
    let length = |size| {
        let (world, _) = banded(size);
        let text = GameSave::new(&world, None, &TerrainEdits::new())
            .to_ron()
            .unwrap();
        let back = GameSave::from_ron(&text).unwrap().world;
        assert_eq!(back.hired_bands, world.hired_bands);
        text.len()
    };
    assert!(length((100, 300)) - length((1, 3)) < 10);
    let (none, _) = start();
    let text = GameSave::new(&none, None, &TerrainEdits::new())
        .to_ron()
        .unwrap();
    assert!(!text.contains("hired_bands"));
}

/// Every line about them reads as a sentence, for one and for many.
#[test]
fn what_is_said_of_them() {
    let (world, captain) = banded((1, 3));
    for (gone, left) in [(0, 4), (1, 3), (2, 2), (4, 0)] {
        for cause in [Some(Cause::Unpaid), Some(Cause::Spirits), None] {
            let news = BandNews {
                captain,
                gone,
                left,
                cause,
            };
            let line = varif_core::text::event_line(&world, &Event::BandLeaves(news));
            assert!(line.ends_with('.') && line.contains("Donold"), "{line}");
        }
    }
    let lines = world.company_page().unwrap().lines;
    let line = "1 hired hand and 3 hired guards under Donold";
    assert!(lines.iter().any(|l| l.starts_with(line)), "{lines:?}");
}
