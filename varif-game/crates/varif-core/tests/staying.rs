//! Spirits, reasons to stay, paydays and leaving (plan track T5).

mod common;
use common::FIRST_LEG;
use varif_core::staying::{
    ANSWER_DAYS, AWAY_DAYS, BED_NIGHT, COLD, DEFEATS_BORNE, FAR_FROM_ROAD, FIRST_SPIRITS,
    FORGOTTEN_DAYS, GOOD_NIGHT, GRIEF, HUNGER, LOW_REGARD, LOW_SPIRITS, PAYDAY, PROMISE_DAYS,
    QUIET_DAYS, THIRST, UNPAID,
};
use varif_core::{
    load_world, load_world_with, week_wages, Answer, Cause, Command, CommandError, Date,
    DebugCommand, Event, GameMinutes, Item, ItemType, OffRoad, PersonId, Reason, SiteKind, Tale,
    Tone, World, WorldCell,
};

fn start() -> World {
    let mut world = load_world(FIRST_LEG).expect("the first leg data should load");
    common::without_encounters(&mut world);
    empty_packs(&mut world);
    world
}

fn empty_packs(world: &mut World) {
    for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
        sheet.inventory.clear();
    }
}

fn debug(world: &mut World, command: DebugCommand) -> Vec<Event> {
    world.apply(Command::Debug(command)).unwrap()
}

fn donold(world: &World) -> PersonId {
    world.person_by_key("donold").unwrap()
}

/// Donold follows for `reason`, from today.
fn following(reason: Option<Reason>) -> (World, PersonId) {
    let mut world = start();
    let person = donold(&world);
    debug(&mut world, DebugCommand::SetReason { person, reason });
    (world, person)
}

fn set_spirits(world: &mut World, person: PersonId, spirits: u32) {
    debug(world, DebugCommand::SetSpirits { person, spirits });
}

fn set_regard(world: &mut World, person: PersonId, index: u32) {
    let set = Command::SetAttitude { person, index };
    world.apply(set).unwrap();
}

/// The date `days` from now, with nothing happening between.
fn skip(world: &mut World, days: u32) {
    world.date = world.date.plus_days(days);
}

fn provision(world: &mut World) {
    debug(world, DebugCommand::Provision { days: 3 });
}

/// A night in camp with all they need, and the pack-up after it.
fn good_night(world: &mut World) -> Vec<Event> {
    provision(world);
    night(world)
}

/// A night in camp on what there is.
fn night(world: &mut World) -> Vec<Event> {
    // Rested enough that hunger is all that tells on them.
    for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
        sheet.health = 100;
        sheet.fatigue = 100;
    }
    if world.may_camp() == Err(CommandError::CannotCampInTown) {
        let to = world.find_place("falls").unwrap();
        let time = GameMinutes::from_hours(1);
        world.apply(Command::Travel { to, time }).unwrap();
    }
    let mut events = world.apply(Command::MakeCamp).unwrap();
    // Whoever has something to say says it before anyone sleeps.
    if world.who_asks().is_none() {
        events.extend(world.apply(Command::Rest).unwrap());
    }
    // Not by the command, which waits for an answer when somebody asks.
    world.camped = false;
    events
}

fn purse(world: &mut World, copper: u32) {
    let player = world.player_id().unwrap();
    for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
        let coin = |item: &Item| ItemType::COINS.contains(&item.item_type);
        sheet.inventory.retain(|item| !coin(item));
    }
    if copper > 0 {
        let sheet = world.people[player.index()].sheet.as_mut().unwrap();
        sheet.carry(Item::supply(ItemType::Copper, copper));
    }
}

/// Runs the clock to the first minute of the next payday.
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

fn asks(events: &[Event], person: PersonId) -> Option<Cause> {
    events.iter().find_map(|event| match event {
        Event::AsksToSpeak {
            person: who,
            cause,
            back: false,
        } if *who == person => Some(*cause),
        _ => None,
    })
}

fn gone(events: &[Event], person: PersonId) -> Option<Option<Cause>> {
    events.iter().find_map(|event| match event {
        Event::WalkedOut { person: who, cause } if *who == person => Some(*cause),
        _ => None,
    })
}

fn answer(world: &mut World, answer: Answer) -> Vec<Event> {
    world.apply(Command::AnswerCompanion(answer)).unwrap()
}

fn follows(world: &World, person: PersonId) -> bool {
    world.person(person).unwrap().in_party
}

fn tale(world: &mut World, tone: Tone) {
    let tale = Tale {
        key: format!("tale-{}", world.tales.len()),
        text: "did a thing".to_string(),
        at: world.party_at,
        on: world.date,
        tone,
        size: 1,
    };
    world.tales.push(tale);
}

#[test]
fn a_night_moves_spirits_by_what_it_lacked() {
    let (mut world, id) = following(None);
    assert_eq!(world.spirits(id), Some(FIRST_SPIRITS));
    good_night(&mut world);
    assert_eq!(world.spirits(id), Some(FIRST_SPIRITS + GOOD_NIGHT));
    empty_packs(&mut world);
    set_spirits(&mut world, id, 60);
    night(&mut world);
    assert_eq!(world.spirits(id), Some(60 - HUNGER - THIRST - COLD));
    // The player has no spirits to keep.
    assert_eq!(world.spirits(world.player_id().unwrap()), None);
}

#[test]
fn a_bond_bears_hunger_and_thirst_longest() {
    let nights = |reason| {
        let (mut world, id) = following(reason);
        (1..).find(|_| {
            night(&mut world);
            world.why_leave(id).is_some()
        })
    };
    let bond = nights(Some(Reason::Bond)).unwrap();
    assert!(bond > nights(Some(Reason::Renown)).unwrap());
    assert!(bond > nights(None).unwrap());
}

#[test]
fn a_bed_lifts_them_and_a_death_does_not() {
    let (mut world, id) = following(None);
    purse(&mut world, 1_000);
    let here = world.place(world.party_at).unwrap();
    let sites = here.sites.iter();
    let inn = sites
        .clone()
        .position(|site| site.kind == SiteKind::Inn)
        .map(|index| varif_core::SiteId(index as u32));
    world.apply(Command::Walk { to: inn.unwrap() }).unwrap();
    world.apply(Command::Sleep).unwrap();
    assert_eq!(world.spirits(id), Some(FIRST_SPIRITS + BED_NIGHT));

    let mut friend = world.person(id).unwrap().clone();
    friend.key = "friend".to_string();
    world.people.push(friend);
    let person = PersonId(world.people.len() as u32 - 1);
    world.apply(Command::Kill { person, by: None }).unwrap();
    assert_eq!(world.spirits(id), Some(FIRST_SPIRITS + BED_NIGHT - GRIEF));
}

#[test]
fn wages_are_paid_on_seldyn_for_the_days_worked() {
    let (mut world, id) = following(Some(Reason::Wage));
    let week = week_wages(0, 1);
    assert_eq!(world.wage_of(id), Some(week));
    purse(&mut world, 10_000);
    let began = world.date;
    let events = to_payday(&mut world);
    let days = world.date.days_since(began);
    let owed = week * days / 5;
    assert!(days < 5, "they joined in the middle of a week");
    assert!(events.contains(&Event::WagesPaid {
        people: 1,
        copper: owed
    }));
    assert_eq!(world.party_purse(), 10_000 - owed);
    to_payday(&mut world);
    assert_eq!(world.party_purse(), 10_000 - owed - week);
    // Someone who does not fight is paid as a hand.
    let fights = false;
    debug(&mut world, DebugCommand::SetFights { person: id, fights });
    assert_eq!(world.wage_of(id), Some(week_wages(1, 0)));
}

#[test]
fn nobody_else_is_paid() {
    for reason in [None, Some(Reason::Bond), Some(Reason::Renown)] {
        let (mut world, _) = following(reason);
        purse(&mut world, 1_000);
        to_payday(&mut world);
        assert_eq!(world.party_purse(), 1_000);
    }
}

#[test]
fn a_missed_payday_brings_a_warning_and_paying_settles_it() {
    let (mut world, id) = following(Some(Reason::Wage));
    purse(&mut world, 0);
    let events = to_payday(&mut world);
    let owed = world.wages_owed(id);
    assert!(events.contains(&Event::WagesMissed {
        people: 1,
        copper: owed
    }));
    assert_eq!(world.spirits(id), Some(FIRST_SPIRITS - UNPAID));
    assert_eq!(asks(&good_night(&mut world), id), Some(Cause::Unpaid));

    // Nothing else can be done until they have an answer.
    let refused = world.apply(Command::MakeCamp);
    assert_eq!(refused, Err(CommandError::Stopped));
    let page = world.pressing_page().unwrap();
    let pay = &page.choices[0];
    assert_eq!(pay.command, Command::AnswerCompanion(Answer::Pay));
    assert!(pay.why_not.is_some(), "there is no coin for it");
    let before = world.clone();
    let refused = world.apply(pay.command.clone());
    assert_eq!(refused, Err(CommandError::CannotAfford));
    assert_eq!(world, before);

    purse(&mut world, owed);
    answer(&mut world, Answer::Pay);
    assert_eq!(world.party_purse(), 0);
    assert_eq!(world.why_leave(id), None);
    assert!(world.pressing_page().is_none());
    skip(&mut world, ANSWER_DAYS);
    assert_eq!(gone(&good_night(&mut world), id), None);
}

#[test]
fn someone_paid_does_not_mind_what_people_say() {
    let shamed = |reason| {
        let (mut world, id) = following(Some(reason));
        tale(&mut world, Tone::Feared);
        world.why_leave(id)
    };
    assert_eq!(shamed(Reason::Wage), None);
    assert_eq!(shamed(Reason::Bond), None);
    assert_eq!(shamed(Reason::Renown), Some(Cause::Shame));
}

#[test]
fn renown_is_driven_off_by_quiet_and_by_defeats() {
    let (mut world, id) = following(Some(Reason::Renown));
    skip(&mut world, QUIET_DAYS - 1);
    assert_eq!(world.why_leave(id), None);
    skip(&mut world, 1);
    assert_eq!(world.why_leave(id), Some(Cause::Quiet));
    tale(&mut world, Tone::Honoured);
    assert_eq!(world.why_leave(id), None);
    let service = world.people[id.index()].service.as_mut().unwrap();
    service.defeats = DEFEATS_BORNE;
    assert_eq!(world.why_leave(id), Some(Cause::Defeats));
    // Telling them why settles what is done.
    assert_eq!(asks(&good_night(&mut world), id), Some(Cause::Defeats));
    answer(&mut world, Answer::Explain);
    assert_eq!(world.why_leave(id), None);
}

#[test]
fn their_own_road_ends_where_it_was_going_or_where_you_turn_back() {
    let to = || Reason::OwnRoad {
        to: "falls".to_string(),
    };
    let (mut world, id) = following(Some(to()));
    good_night(&mut world);
    assert_eq!(world.why_leave(id), None);
    let falls = world.find_place("falls").unwrap();
    let far = world.places.iter().position(|place| place.key == "atzhaim");
    let far = varif_core::PlaceId(far.unwrap() as u32);
    let site = None;
    debug(&mut world, DebugCommand::Teleport { place: far, site });
    assert_eq!(world.why_leave(id), Some(Cause::TurnedBack));
    debug(&mut world, DebugCommand::Teleport { place: falls, site });
    assert_eq!(world.why_leave(id), None);
    world.party_site = None;
    let service = world.people[id.index()].service.as_mut().unwrap();
    service.arrived = true;
    assert_eq!(world.why_leave(id), Some(Cause::Arrived));
}

#[test]
fn only_a_named_companion_minds_their_regard() {
    for (reason, minds) in [
        (Some(Reason::Bond), true),
        (Some(Reason::Wage), true),
        (None, false),
    ] {
        let (mut world, id) = following(reason);
        set_regard(&mut world, id, LOW_REGARD);
        assert_eq!(world.why_leave(id), None);
        set_regard(&mut world, id, LOW_REGARD - 1);
        assert_eq!(world.why_leave(id), minds.then_some(Cause::Regard));
    }
}

#[test]
fn an_answer_buys_time_and_then_they_are_gone() {
    for (said, days) in [
        (Answer::Promise, PROMISE_DAYS),
        (Answer::Explain, ANSWER_DAYS),
    ] {
        let (mut world, id) = following(Some(Reason::Bond));
        set_regard(&mut world, id, 20);
        let events = good_night(&mut world);
        assert_eq!(asks(&events, id), Some(Cause::Regard));
        assert_eq!(gone(&events, id), None, "a warning comes first");
        let told = world.date;
        answer(&mut world, said);
        // They ask once.
        world.date = told.plus_days(days - 2);
        let events = good_night(&mut world);
        assert_eq!((asks(&events, id), gone(&events, id)), (None, None));
        world.date = told.plus_days(days);
        let events = good_night(&mut world);
        assert_eq!(gone(&events, id), Some(Some(Cause::Regard)));
        assert!(!follows(&world, id));
        let left = world.person(id).unwrap();
        assert!(left.homeward.is_some(), "they walk home");
        // A broken promise costs more than going on as before.
        let regard = left.sheet.as_ref().unwrap().role.attitude().unwrap();
        assert_eq!(regard < 20, said == Answer::Promise);
    }
}

#[test]
fn a_matter_long_mended_is_warned_of_again() {
    let (mut world, id) = following(Some(Reason::Bond));
    set_regard(&mut world, id, 20);
    good_night(&mut world);
    answer(&mut world, Answer::Promise);
    set_regard(&mut world, id, 60);
    skip(&mut world, FORGOTTEN_DAYS);
    assert_eq!(gone(&good_night(&mut world), id), None);
    set_regard(&mut world, id, 20);
    let events = good_night(&mut world);
    assert_eq!(gone(&events, id), None);
    assert_eq!(asks(&events, id), Some(Cause::Regard));
}

#[test]
fn letting_them_go_has_no_hard_feelings() {
    let (mut world, id) = following(None);
    set_spirits(&mut world, id, LOW_SPIRITS - 10);
    assert_eq!(asks(&good_night(&mut world), id), Some(Cause::Spirits));
    answer(&mut world, Answer::LetGo);
    assert!(!follows(&world, id));
    assert_eq!(world.person(id).unwrap().left, None);
    assert!(world.pressing_page().is_none());
}

/// Donold has been warned of, and his time is up.
fn about_to_go() -> (World, PersonId) {
    let (mut world, id) = following(Some(Reason::Bond));
    set_regard(&mut world, id, 20);
    good_night(&mut world);
    answer(&mut world, Answer::Explain);
    skip(&mut world, ANSWER_DAYS);
    (world, id)
}

#[test]
fn nobody_goes_far_from_any_road() {
    let (mut world, id) = about_to_go();
    let off = OffRoad {
        cell: WorldCell::new(FAR_FROM_ROAD as i32, 0),
        stepped_off: Some(WorldCell::new(0, 0)),
        left: world.journey.unwrap(),
        carry: 0,
        last_encounter_roll: Some(world.date),
    };
    world.journey = None;
    world.off_road = Some(off);
    assert!(!world.can_part());
    assert_eq!(gone(&good_night(&mut world), id), None);
    world.off_road.as_mut().unwrap().cell.x -= 1;
    assert!(world.can_part());
    assert!(gone(&good_night(&mut world), id).is_some());
}

#[test]
fn nobody_goes_in_a_fight_or_while_held() {
    let (mut world, id) = about_to_go();
    let mut fighting = world.clone();
    let place = fighting.party_at;
    debug(&mut fighting, DebugCommand::Teleport { place, site: None });
    let foe = (0..fighting.people.len() as u32)
        .map(PersonId)
        .find(|id| {
            let person = fighting.person(*id).unwrap();
            !person.in_party && person.sheet.is_some() && !fighting.is_essential(*id)
        })
        .unwrap();
    let (at, site) = (fighting.party_at, fighting.party_site);
    let person = &mut fighting.people[foe.index()];
    (person.at, person.site) = (at, site);
    person.schedule = Default::default();
    fighting.npc_walks.clear();
    fighting.party_pos = None;
    fighting
        .apply(Command::BeginFight { person: foe })
        .expect("they are here to be fought");
    assert!(!fighting.can_part());

    let capture = DebugCommand::Capture {
        kind: varif_core::CaptorKind::Robbers,
        by: None,
        away: Vec::new(),
    };
    debug(&mut world, capture);
    assert!(!world.can_part());
    // Nor is anyone paid.
    debug(
        &mut world,
        DebugCommand::SetReason {
            person: id,
            reason: Some(Reason::Wage),
        },
    );
    let events = debug(&mut world, DebugCommand::AdvanceMinutes { minutes: 60 });
    assert_eq!(gone(&events, id), None);
    assert!(follows(&world, id));
}

/// Donold gone over `cause`, and home.
fn left_over(reason: Reason, low: impl Fn(&mut World, PersonId)) -> (World, PersonId, Date) {
    let (mut world, id) = following(Some(reason));
    low(&mut world, id);
    good_night(&mut world);
    answer(&mut world, Answer::Promise);
    skip(&mut world, PROMISE_DAYS);
    low(&mut world, id);
    assert!(gone(&good_night(&mut world), id).is_some());
    let on = world.date;
    (world, id, on)
}

fn would_return(world: &mut World) -> bool {
    good_night(world);
    world.who_asks().is_some_and(|asking| asking.back)
}

#[test]
fn someone_who_left_comes_back_once_when_it_is_mended() {
    let low = |world: &mut World, id| set_regard(world, id, 20);
    let (mut world, id, on) = left_over(Reason::Bond, low);
    set_regard(&mut world, id, 60);
    assert!(!would_return(&mut world), "not so soon");
    world.date = on.plus_days(AWAY_DAYS);
    assert!(would_return(&mut world));
    let page = world.pressing_page().unwrap();
    assert!(page.title.contains("Donold"));
    answer(&mut world, Answer::TakeBack);
    assert!(follows(&world, id));
    assert_eq!(world.spirits(id), Some(FIRST_SPIRITS));

    // The second time is the last.
    set_regard(&mut world, id, 20);
    good_night(&mut world);
    answer(&mut world, Answer::Explain);
    skip(&mut world, ANSWER_DAYS);
    good_night(&mut world);
    assert!(!follows(&world, id));
    set_regard(&mut world, id, 90);
    skip(&mut world, AWAY_DAYS);
    assert!(!would_return(&mut world));
}

#[test]
fn it_must_be_mended_and_they_can_be_sent_away() {
    let low = |world: &mut World, id| set_regard(world, id, 20);
    let (mut world, id, _) = left_over(Reason::Bond, low);
    skip(&mut world, AWAY_DAYS);
    assert!(!would_return(&mut world), "nothing has changed");
    tale(&mut world, Tone::Honoured);
    assert!(would_return(&mut world));
    answer(&mut world, Answer::TurnAway);
    assert!(!follows(&world, id));
    assert!(!would_return(&mut world));
}

#[test]
fn someone_unpaid_comes_back_for_what_they_are_owed() {
    let low = |world: &mut World, id: PersonId| {
        purse(world, 0);
        to_payday(world);
        assert_eq!(world.why_leave(id), Some(Cause::Unpaid));
    };
    let (mut world, id, _) = left_over(Reason::Wage, low);
    let owed = world.person(id).unwrap().left.unwrap().owed;
    assert!(owed > 0);
    skip(&mut world, AWAY_DAYS);
    assert!(!would_return(&mut world));
    purse(&mut world, owed);
    assert!(would_return(&mut world));
    answer(&mut world, Answer::TakeBack);
    assert!(follows(&world, id));
    assert_eq!(world.party_purse(), 0);
}

#[test]
fn a_save_keeps_who_is_asking() {
    let (mut world, id) = following(Some(Reason::Bond));
    set_regard(&mut world, id, 20);
    good_night(&mut world);
    let text = ron::to_string(&world).unwrap();
    let loaded: World = ron::from_str(&text).unwrap();
    assert_eq!(loaded.who_asks(), world.who_asks());
    assert!(loaded.who_asks().is_some());
}

#[test]
fn the_company_page_says_how_everyone_is() {
    let (mut world, id) = following(Some(Reason::Wage));
    let page = |world: &World| world.company_page().unwrap().lines.join("\n");
    let lines = page(&world);
    assert!(lines.contains("Donold Audsen, here for a wage: good spirits."));
    assert!(lines.contains("paid on Seldyn"));
    set_spirits(&mut world, id, 10);
    assert!(page(&world).contains("wretched spirits"));
}

#[test]
fn the_people_files_say_why_they_come() {
    let factions = include_str!("../../../data/factions.ron");
    let world = load_world_with(FIRST_LEG, Some(factions), &common::people()).unwrap();
    for (key, reason) in [
        ("donold", Reason::Bond),
        ("maikah-umbryhelm", Reason::Bond),
        ("lukrun", Reason::Wage),
    ] {
        let id = world.person_by_key(key).unwrap();
        assert_eq!(world.person(id).unwrap().follows_for, Some(reason));
    }
}
