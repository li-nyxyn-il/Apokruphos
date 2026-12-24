//! Being held (Death and Capture, S3): who is taken, the one choice a day,
//! and a way out from every start.

use varif_core::captivity::{
    CAPTOR_LIKES_AT, ESCAPE_BASE, ESCAPE_EACH_COMPANION, ESCAPE_FRIEND_OUTSIDE, LONGEST_HELD_DAYS,
    RANSOM_STEP, TALK_REGARD,
};
use varif_core::combat::{DefeatTable, Fate, FateRule, FOES};
use varif_core::command::AdvanceKind;
use varif_core::trade::trade_book;
use varif_core::{
    load_world, mob, Animal, AnimalCondition, CaptiveChoice, CaptorKind, Character, Command,
    CommandError, DebugCommand, EquipSlot, Equipped, Event, FactionId, Freedom, GameMinutes,
    GameSave, Item, ItemType, Lender, MobId, PersonId, Role, TerrainEdits, TimeMode, Wagon, World,
    OX, WAGON_OXEN,
};

mod common;
use common::{without_encounters, FIRST_LEG};

fn start() -> World {
    let mut world = load_world(FIRST_LEG).unwrap();
    without_encounters(&mut world);
    world
}

fn person(world: &World, key: &str) -> PersonId {
    let index = world.people.iter().position(|p| p.key == key);
    PersonId(index.expect("the person should exist") as u32)
}

fn sheet(world: &mut World, id: PersonId) -> &mut Character {
    world.people[id.index()].sheet.as_mut().unwrap()
}

fn set_attitude(world: &mut World, id: PersonId, to: u32) {
    if let Role::Npc { attitude, .. } = &mut sheet(world, id).role {
        *attitude = to;
    }
}

/// Nobody would pay a copper for the player.
fn friendless(world: &mut World) {
    for person in &mut world.people {
        if let Some(sheet) = person.sheet.as_mut() {
            if let Role::Npc { attitude, .. } = &mut sheet.role {
                *attitude = (*attitude).min(50);
            } else {
                sheet.secondary.clear();
            }
        }
    }
}

/// The player alone: every companion has gone home.
fn alone(world: &mut World) {
    let companions: Vec<PersonId> = companions(world);
    for person in companions {
        let leave = DebugCommand::LeaveParty { person };
        world.apply(Command::Debug(leave)).unwrap();
    }
}

fn companions(world: &World) -> Vec<PersonId> {
    (0..world.people.len() as u32)
        .map(PersonId)
        .filter(|id| {
            let p = world.person(*id).unwrap();
            p.in_party && !p.is_player()
        })
        .collect()
}

fn capture(world: &mut World, kind: CaptorKind, by: Option<PersonId>, away: Vec<PersonId>) {
    let capture = DebugCommand::Capture { kind, by, away };
    world.apply(Command::Debug(capture)).unwrap();
    assert!(world.is_held());
}

fn choose(world: &mut World, choice: CaptiveChoice) -> Result<Vec<Event>, CommandError> {
    world.apply(Command::Captive(choice))
}

/// Waits until free. The days it took, and how it ended.
fn wait_it_out(world: &mut World) -> (u64, Freedom) {
    let from = world.absolute_minute();
    for _ in 0..20 {
        let events = choose(world, CaptiveChoice::Wait).unwrap();
        if let Some(how) = freed(&events) {
            assert!(!world.is_held());
            let days = (world.absolute_minute() - from).div_ceil(24 * 60);
            return (days, how);
        }
    }
    panic!("still held after twenty waits");
}

fn freed(events: &[Event]) -> Option<Freedom> {
    events.iter().find_map(|event| match event {
        Event::Freed { how } => Some(how.clone()),
        _ => None,
    })
}

fn blade() -> Item {
    let mut blade = Item::goods("Old blade", 1);
    blade.slot = Some(EquipSlot::MainHand);
    blade
}

/// Something of every sort in the player's hands and pack.
fn load_up(world: &mut World) {
    let player = world.player_id().unwrap();
    let good = trade_book().goods.iter();
    let mut good = good
        .map(|good| good.item.clone())
        .find(|item| !item.item_type.is_supply() && item.slot.is_none())
        .expect("the trade book has goods");
    good.count = 3;
    let mut letter = good.clone();
    letter.story = true;
    letter.count = 1;
    let mut story_blade = blade();
    story_blade.name = "Storied blade".into();
    story_blade.story = true;
    let mut spare = blade();
    spare.name = "Spare blade".into();
    let sheet = sheet(world, player);
    sheet.inventory.clear();
    sheet.equipped = vec![
        Equipped {
            slot: EquipSlot::MainHand,
            item: blade(),
        },
        Equipped {
            slot: EquipSlot::OffHand,
            item: story_blade,
        },
    ];
    for item in [
        good,
        letter,
        spare,
        Item::goods("A pressed flower", 1),
        Item::supply(ItemType::Food, 4),
        Item::supply(ItemType::Silver, 2),
    ] {
        sheet.carry(item);
    }
}

fn sorted(items: &[Item]) -> Vec<(String, bool, u32)> {
    let mut names: Vec<_> = items
        .iter()
        .map(|item| (item.name.clone(), item.story, item.count))
        .collect();
    names.sort();
    names
}

/// From every town, at every sort of captor's hands, with nobody and
/// nothing, waiting ends it within ten days, and the party can go on.
#[test]
fn waiting_ends_it_within_ten_days_from_every_start() {
    let mut base = start();
    alone(&mut base);
    friendless(&mut base);
    let player = base.player_id().unwrap();
    sheet(&mut base, player).inventory.clear();
    let captor = person(&base, "jhonnohj");
    for at in 0..base.places.len() as u32 {
        let place = varif_core::PlaceId(at);
        for hour in [0, 5, 6, 13, 23] {
            let mut town = base.clone();
            let teleport = DebugCommand::Teleport { place, site: None };
            town.apply(Command::Debug(teleport)).unwrap();
            town.hour = hour;
            for kind in CaptorKind::ALL {
                for by in [None, Some(captor)] {
                    let mut world = town.clone();
                    let since = world.absolute_minute();
                    capture(&mut world, kind, by, vec![]);
                    assert!(world.ransom_offers().is_empty());
                    let (_, how) = wait_it_out(&mut world);
                    assert_eq!(how, Freedom::LetGo);
                    let held = world.absolute_minute() - since;
                    assert!(held <= LONGEST_HELD_DAYS * 24 * 60, "{held} minutes");
                    assert!(!world.pylgrym_dead());
                    world.apply(Command::Wait { hours: 1 }).unwrap();
                }
            }
        }
    }
}

/// Held on the road, the party is let go on the same road and walks on.
#[test]
fn held_on_the_road_the_party_goes_on_from_there() {
    let mut world = start();
    let to = world.find_place("falls").unwrap();
    let time = GameMinutes::from_hours(2);
    world.apply(Command::Travel { to, time }).unwrap();
    let journey = world.journey.expect("on the road");
    let all = companions(&world);
    capture(&mut world, CaptorKind::Robbers, None, vec![]);
    assert_eq!(world.captivity.as_ref().unwrap().with, all);
    let refused = Command::Travel { to, time };
    assert_eq!(world.apply(refused.clone()), Err(CommandError::Held));
    assert_eq!(wait_it_out(&mut world).1, Freedom::LetGo);
    assert_eq!(world.journey, Some(journey));
    world.apply(refused).unwrap();
}

/// Robbers keep the coins and the goods. Everything else comes back, to the
/// hand it was in, however it ends. Story items are never taken.
#[test]
fn what_is_kept_for_the_party_comes_back_however_it_ends() {
    for kind in CaptorKind::ALL {
        for how in ["wait", "rescue", "escape", "talk", "ransom", "let go"] {
            let mut world = start();
            let player = world.player_id().unwrap();
            let captor = person(&world, "jhonnohj");
            let friend = person(&world, "hest");
            load_up(&mut world);
            let before = sheet(&mut world, player).clone();
            let away = match how {
                "rescue" => companions(&world),
                _ => vec![],
            };
            capture(&mut world, kind, Some(captor), away);

            let held = sheet(&mut world, player).clone();
            assert_eq!(held.purse(), 0);
            let story = |items: &[Item]| items.iter().filter(|i| i.story).count();
            assert_eq!(story(&held.inventory), story(&before.inventory));
            assert!(held.in_slot(EquipSlot::OffHand).is_some(), "a story item");
            assert!(held.in_slot(EquipSlot::MainHand).is_none());
            assert_eq!(held.holding(ItemType::Food), 4);
            assert_eq!(held.holding_goods("A pressed flower"), 1);
            assert_eq!(held.holding_goods("Spare blade"), 0);

            match how {
                "escape" => {
                    let night = |world: &mut World| {
                        choose(world, CaptiveChoice::Escape).unwrap();
                        !world.is_held()
                    };
                    assert!((0..10).any(|_| night(&mut world)));
                }
                "talk" if kind != CaptorKind::Law => {
                    set_attitude(&mut world, captor, CAPTOR_LIKES_AT - TALK_REGARD);
                    let events = choose(&mut world, CaptiveChoice::Talk).unwrap();
                    assert_eq!(freed(&events), Some(Freedom::WonOver));
                }
                "ransom" => {
                    // Not one of the captor's own, who would not pay.
                    sheet(&mut world, friend).primary = FactionId::BANDIT;
                    set_attitude(&mut world, friend, 90);
                    let from = Lender::Person(friend);
                    choose(&mut world, CaptiveChoice::Ransom { from }).unwrap();
                    let (_, ended) = wait_it_out(&mut world);
                    assert!(matches!(ended, Freedom::Ransomed { .. }));
                }
                "let go" => {
                    world.apply(Command::Debug(DebugCommand::LetGo)).unwrap();
                }
                _ => {
                    wait_it_out(&mut world);
                }
            }
            assert!(!world.is_held(), "{kind:?} {how}");
            let after = sheet(&mut world, player).clone();
            assert_eq!(after.in_slot(EquipSlot::MainHand), Some(&blade()));
            if kind == CaptorKind::Robbers {
                assert_eq!(after.purse(), 0);
                assert_eq!(after.holding_goods("Spare blade"), 1);
                let robber = sheet(&mut world, captor);
                assert_eq!(robber.holding(ItemType::Silver), 2, "they have them");
            } else {
                assert_eq!(sorted(&after.inventory), sorted(&before.inventory));
            }
        }
    }
}

/// A companion who got away comes on the third night, every time.
#[test]
fn a_free_companion_comes_on_the_third_night() {
    let mut world = start();
    let away = companions(&world);
    assert!(!away.is_empty());
    capture(&mut world, CaptorKind::Robbers, None, away.clone());
    assert!(world.captivity.as_ref().unwrap().with.is_empty());
    let since = world.date;
    let (_, how) = wait_it_out(&mut world);
    assert_eq!(how, Freedom::Rescued { by: away[0] });
    assert_eq!(world.date.days_since(since), 3);
}

/// One who has died since does not come.
#[test]
fn the_dead_do_not_come_to_the_rescue() {
    let mut world = start();
    let away = companions(&world);
    capture(&mut world, CaptorKind::Robbers, None, away.clone());
    for person in away {
        world.apply(Command::Kill { person, by: None }).unwrap();
    }
    assert_eq!(world.escape_odds(), Some(ESCAPE_BASE));
    assert_eq!(wait_it_out(&mut world).1, Freedom::LetGo);
}

/// A save made while held goes on to the same end.
#[test]
fn a_save_made_while_held_loads() {
    let mut world = start();
    load_up(&mut world);
    let captor = person(&world, "jhonnohj");
    capture(&mut world, CaptorKind::Family, Some(captor), vec![]);
    choose(&mut world, CaptiveChoice::Escape).unwrap();
    let text = GameSave::new(&world, None, &TerrainEdits::default())
        .to_ron()
        .unwrap();
    let mut loaded = GameSave::from_ron(&text).unwrap().world;
    assert_eq!(loaded.captivity, world.captivity);
    if world.is_held() {
        assert_eq!(wait_it_out(&mut loaded), wait_it_out(&mut world));
    }
    assert_eq!(loaded, world);
}

/// However the clock moves on, the way out is not missed.
#[test]
fn jumping_the_clock_does_not_skip_the_way_out() {
    let mut held = start();
    capture(&mut held, CaptorKind::Robbers, None, vec![]);
    let days = LONGEST_HELD_DAYS as u32 + 4;
    let mut date = held.date;
    for _ in 0..days {
        date = date.next_day();
    }
    let jump = |simulate| {
        Command::Debug(DebugCommand::SetClock {
            date,
            hour: 9,
            minute: 30,
            simulate,
        })
    };
    for simulate in [true, false] {
        let mut world = held.clone();
        let events = world.apply(jump(simulate)).unwrap();
        assert_eq!(freed(&events), Some(Freedom::LetGo), "simulate {simulate}");
        assert!(!world.is_held());
    }
    // In one call, and in real time second by second.
    let mut world = held.clone();
    let moved = world.advance(days * 24 * 60, AdvanceKind::Spend);
    assert_eq!(freed(&moved.events), Some(Freedom::LetGo));
    let mut world = held.clone();
    world.time_mode = TimeMode::RealTime;
    world.clock_paused = false;
    let moved = world.advance_seconds(days * 24 * 60 * 60);
    assert_eq!(freed(&moved.events), Some(Freedom::LetGo));

    // Put back, the days start again from then and are still ten.
    let mut world = held.clone();
    world.apply(Command::Wait { hours: 1 }).unwrap_err();
    choose(&mut world, CaptiveChoice::Wait).unwrap();
    let back = DebugCommand::SetClock {
        date: load_world(FIRST_LEG).unwrap().date,
        hour: 0,
        minute: 0,
        simulate: false,
    };
    world.apply(Command::Debug(back)).unwrap();
    let (days, _) = wait_it_out(&mut world);
    assert!(days <= LONGEST_HELD_DAYS);
}

/// One thing a day: a second is refused until dawn, and waiting never is.
#[test]
fn there_is_one_choice_a_day() {
    let mut world = start();
    let captor = person(&world, "jhonnohj");
    set_attitude(&mut world, captor, 20);
    capture(&mut world, CaptorKind::Family, Some(captor), vec![]);
    choose(&mut world, CaptiveChoice::Talk).unwrap();
    if world.conversation.is_some() {
        world.apply(Command::EndConversation).unwrap();
    }
    for again in [CaptiveChoice::Talk, CaptiveChoice::Escape] {
        assert_eq!(choose(&mut world, again), Err(CommandError::ChosenToday));
    }
    let page = world.captive_page().unwrap();
    let open: Vec<_> = page
        .choices
        .iter()
        .filter(|c| c.why_not.is_none())
        .collect();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].command, Command::Captive(CaptiveChoice::Wait));
    choose(&mut world, CaptiveChoice::Wait).unwrap();
    assert_eq!((world.hour, world.minute), (6, 0));
    choose(&mut world, CaptiveChoice::Talk).unwrap();
}

/// The odds are what the page says, a failure is a light wound, and the
/// same night always goes the same way.
#[test]
fn an_escape_goes_by_its_odds() {
    let mut world = start();
    friendless(&mut world);
    let player = world.player_id().unwrap();
    let count = companions(&world).len() as u32;
    let mut one_free = world.clone();
    let first = companions(&world)[0];
    capture(&mut one_free, CaptorKind::Robbers, None, vec![first]);
    assert_eq!(
        one_free.escape_odds(),
        Some(ESCAPE_BASE + ESCAPE_EACH_COMPANION * (count - 1) + ESCAPE_FRIEND_OUTSIDE)
    );
    alone(&mut world);
    let (mut out, tries) = (0, 400);
    for seed in 0..tries {
        let mut world = world.clone();
        world.game_seed = Some(seed);
        capture(&mut world, CaptorKind::Robbers, None, vec![]);
        assert_eq!(world.escape_odds(), Some(ESCAPE_BASE));
        let wounds = sheet(&mut world, player).wounds.len();
        let mut again = world.clone();
        let events = choose(&mut world, CaptiveChoice::Escape).unwrap();
        assert_eq!(choose(&mut again, CaptiveChoice::Escape).unwrap(), events);
        if world.is_held() {
            assert!(events.contains(&Event::EscapeFailed { person: player }));
            assert_eq!(sheet(&mut world, player).wounds.len(), wounds + 1);
            assert_eq!(world.hour, 6);
        } else {
            assert_eq!(freed(&events), Some(Freedom::Escaped));
            out += 1;
        }
    }
    let share = out * 100 / tries;
    assert!((24..=36).contains(&share), "{share} in 100 got away");
}

/// A friend pays, by the time a rider is back, and is owed it until it is
/// paid back in conversation.
#[test]
fn a_ransom_is_paid_by_a_friend_and_owed() {
    let mut world = start();
    friendless(&mut world);
    let friend = person(&world, "hest");
    let player = world.player_id().unwrap();
    capture(&mut world, CaptorKind::Robbers, None, vec![]);
    let from = Lender::Person(friend);
    let ask = CaptiveChoice::Ransom { from: from.clone() };
    assert_eq!(choose(&mut world, ask.clone()), Err(CommandError::NoRansom));
    set_attitude(&mut world, friend, 90);
    let level = sheet(&mut world, player).level;
    let price = RANSOM_STEP * (level + 1);
    assert_eq!(world.ransom_offers()[0].copper, price);
    let sent = world.absolute_minute();
    let time = world.ransom_offers()[0].time;
    choose(&mut world, ask.clone()).unwrap();
    let (_, how) = wait_it_out(&mut world);
    assert_eq!(
        how,
        Freedom::Ransomed {
            by: from,
            copper: price
        }
    );
    let took = world.absolute_minute() - sent;
    assert!(took >= u64::from(time.minutes()) && took < u64::from(time.minutes()) + 60);
    assert_eq!(world.owed_to(friend), price);

    // Paid back, once the player has it.
    let (at, site) = (world.party_at, world.party_site);
    let drakos = &mut world.people[friend.index()];
    drakos.schedule = Default::default();
    (drakos.at, drakos.site) = (at, site);
    let line = |world: &World| {
        let options = world.dialogue_options(friend);
        options
            .iter()
            .position(|o| o.text.contains("what I owe you"))
    };
    assert_eq!(line(&world), None);
    sheet(&mut world, player).carry(Item::supply(ItemType::Copper, price + 7));
    world.apply(Command::Interact { person: friend }).unwrap();
    let say = line(&world).expect("they can be paid back");
    world.apply(Command::Say { line: say }).unwrap();
    assert_eq!(world.owed_to(friend), 0);
    assert_eq!(world.party_purse(), 7);
    assert_eq!(line(&world), None);
}

/// Somebody who dies before the coins come pays nothing, and the tenth day
/// still comes.
#[test]
fn a_dead_friend_pays_no_ransom() {
    let mut world = start();
    friendless(&mut world);
    let friend = person(&world, "hest");
    set_attitude(&mut world, friend, 90);
    capture(&mut world, CaptorKind::Robbers, None, vec![]);
    let from = Lender::Person(friend);
    choose(&mut world, CaptiveChoice::Ransom { from }).unwrap();
    let kill = Command::Kill {
        person: friend,
        by: None,
    };
    world.apply(kill).unwrap();
    assert_eq!(wait_it_out(&mut world).1, Freedom::LetGo);
    assert!(world.debts.is_empty());
}

/// Held, the party can do nothing of its own but the day's choice.
#[test]
fn a_captive_goes_nowhere() {
    let mut world = start();
    capture(&mut world, CaptorKind::Robbers, None, vec![]);
    let to = world.find_place("falls").unwrap();
    let time = GameMinutes::from_hours(1);
    for command in [
        Command::Travel { to, time },
        Command::Wait { hours: 1 },
        Command::Step,
        Command::MakeCamp,
        Command::Sleep,
        Command::BeginFight {
            person: person(&world, "jhonnohj"),
        },
    ] {
        let before = world.clone();
        assert_eq!(world.apply(command), Err(CommandError::Held));
        assert_eq!(world, before);
    }
    let free = start().apply(Command::Captive(CaptiveChoice::Wait));
    assert_eq!(free, Err(CommandError::NotHeld));
}

/// A lost fight against someone who takes captives: whoever went down goes
/// with the player, and a companion is never taken alone.
#[test]
fn a_lost_fight_takes_the_player_and_every_fallen_companion() {
    let only = |fate| FateRule {
        allowed: vec![fate],
        default: fate,
    };
    for (player_fate, companion_fate) in [
        (Fate::Capture, Fate::Kill),
        (Fate::Leave, Fate::Capture),
        (Fate::Capture, Fate::Leave),
    ] {
        let mut world = start();
        let player = world.player_id().unwrap();
        let party = companions(&world);
        for id in party.iter().chain([&player]) {
            sheet(&mut world, *id).health = 1;
        }
        let foe = person(&world, "jhonnohj");
        let (at, site) = (world.party_at, world.party_site);
        let jhonnohj = &mut world.people[foe.index()];
        jhonnohj.schedule = Default::default();
        (jhonnohj.at, jhonnohj.site) = (at, site);
        world.apply(Command::BeginFight { person: foe }).unwrap();
        let table = DefeatTable {
            player: only(player_fate),
            followers: only(companion_fate),
        };
        let fight = &mut world.fight.as_mut().unwrap().fight;
        fight.ai.defeat.insert(FOES, table);
        let events = world.apply(Command::AutoResolve).unwrap();
        assert!(world.fight.is_none());
        let Some(held) = &world.captivity else {
            assert_eq!(player_fate, Fate::Leave);
            let taken = |e: &Event| matches!(e, Event::Captured { .. });
            assert!(!events.iter().any(taken), "nobody is taken alone");
            continue;
        };
        assert_eq!(player_fate, Fate::Capture);
        assert_eq!(held.by, Some(foe));
        let mut everyone = [held.with.clone(), held.away.clone()].concat();
        everyone.sort();
        assert_eq!(everyone, party);
        assert!(party.iter().all(|id| !world.person(*id).unwrap().dead));
        wait_it_out(&mut world);
    }
}

#[test]
fn the_partys_horses_and_wagon_are_still_theirs_afterwards() {
    for kind in CaptorKind::ALL {
        let mut world = start();
        let player = world.player_id().unwrap();
        for _ in 0..WAGON_OXEN {
            world.animals.push(Animal {
                name: "Ox".into(),
                mob: MobId::new(OX),
                owner: player,
                condition: AnimalCondition::fresh(mob(&MobId::new(OX)).unwrap()),
            });
        }
        world.wagons.push(Wagon::default());
        let animals = world.animals.clone();
        let party = companions(&world);
        let captor = person(&world, "hest");
        capture(&mut world, kind, Some(captor), Vec::new());
        assert_eq!(companions(&world), party);
        wait_it_out(&mut world);
        assert_eq!(world.animals.len(), animals.len(), "{kind:?}");
        assert!(world.animals.iter().zip(&animals).all(|(now, then)| {
            now.owner == then.owner && now.mob == then.mob && !now.condition.dead
        }));
        assert_eq!(world.wagons.len(), 1, "{kind:?}");
    }
}
