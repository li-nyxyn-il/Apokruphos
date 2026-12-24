//! Lifting a haunt (Rites and Wards design, step P5): a Kraiark does it for a
//! silver and an evening, and someone in camp can try the rite once a night.

use std::collections::BTreeMap;
use varif_core::combat::{CampRite, FightCause, HauntState, RiteUnmoved, Side, Standing};
use varif_core::rites::RITE_OVER_SELF;
use varif_core::{
    load_world_with, Character, Command, CommandError, DebugCommand, Event, FactionId, ItemType,
    MobId, PersonId, RoleId, Tongue, World,
};

mod common;
use common::FIRST_LEG;

/// The world as shipped, with its factions and people.
fn shipped_world() -> World {
    let factions = include_str!("../../../data/factions.ron");
    load_world_with(FIRST_LEG, Some(factions), &common::people()).unwrap()
}

fn sheet_mut(world: &mut World, id: PersonId) -> &mut Character {
    world.people[id.index()].sheet.as_mut().unwrap()
}

fn sheet(world: &World, id: PersonId) -> &Character {
    world.people[id.index()].sheet.as_ref().unwrap()
}

/// A spirit of kind `id` beats the party and haunts the player. Everyone is
/// whole again afterwards.
fn haunt_by(world: &mut World, id: &str) -> u32 {
    world.hour = 23;
    let meet = Command::MeetMobs {
        mob: MobId::new(id),
        count: 1,
    };
    let before = world.haunts.len();
    world.apply(meet).unwrap();
    for f in world.fight.as_mut().unwrap().fight.fighters.values_mut() {
        if f.side == Side::PARTY {
            f.health = 0;
            f.standing = Standing::Downed;
        }
    }
    let plans = BTreeMap::new();
    world.apply(Command::SubmitPlans { plans }).unwrap();
    assert_eq!(world.haunts.len(), before + 1);
    for person in &mut world.people {
        if let Some(sheet) = person.sheet.as_mut().filter(|_| person.in_party) {
            sheet.fatigue = 100;
            sheet.resilience = sheet.max_resilience();
        }
    }
    world.haunts[before].spirit
}

fn beside_the_party(world: &mut World, key: &str) -> PersonId {
    let id = world.person_by_key(key).unwrap();
    world.hour = 12;
    let (place, site) = (world.people[id.index()].at, world.people[id.index()].site);
    let mut debug = |command| world.apply(Command::Debug(command)).unwrap();
    debug(DebugCommand::Teleport { place, site });
    if let Some(cell) = world.npc_cell(id) {
        let cell = DebugCommand::TeleportCell { cell };
        world.apply(Command::Debug(cell)).unwrap();
    }
    id
}

fn the_offer(world: &World, id: PersonId) -> Option<usize> {
    let options = world.dialogue_options(id);
    options.iter().position(|o| o.text.contains("haunts me"))
}

/// Gives the player `count` coins on top of the copper they start with.
fn with_coins(world: &mut World, count: u32) {
    let player = world.player_id().unwrap();
    let coins = sheet_mut(world, player);
    let copper = |item: &&mut varif_core::Item| item.item_type == ItemType::Copper;
    coins.inventory.iter_mut().find(copper).unwrap().count += count;
}

/// Takes every coin off the party.
fn empty_the_purse(world: &mut World) {
    for person in world.people.iter_mut().filter(|p| p.in_party) {
        if let Some(sheet) = person.sheet.as_mut() {
            sheet
                .inventory
                .retain(|item| item.item_type.coin_value().is_none());
        }
    }
    assert_eq!(world.party_purse(), 0);
}

/// A camp the player, haunted by a mahni, shares with Jhonnohj the Kraiark.
fn camp_with_jhonnohj() -> (World, PersonId, PersonId, u32) {
    let mut world = shipped_world();
    let player = world.player_id().unwrap();
    let jhonnohj = world.person_by_key("jhonnohj").unwrap();
    world.people[jhonnohj.index()].in_party = true;
    let spirit = haunt_by(&mut world, "mahni");
    world.camped = true;
    (world, player, jhonnohj, spirit)
}

fn rite(speaker: PersonId, spirit: u32) -> Command {
    Command::SpeakRite { speaker, spirit }
}

fn fights_begun(events: &[Event]) -> usize {
    let begun = |e: &&Event| matches!(e, Event::FightBegan { .. });
    events.iter().filter(begun).count()
}

/// Gives the speaker the litany and nothing else that helps.
fn barely_able(world: &mut World, id: PersonId) {
    let sheet = sheet_mut(world, id);
    sheet.litany = true;
    sheet.spirit_names.clear();
    sheet.tongues.retain(|t| *t != Tongue::Yhlgori);
}

/// Plays the same camp on later and later nights until the rite comes out
/// `correct`.
fn until(world: &World, speaker: PersonId, spirit: u32, correct: bool) -> (World, Vec<Event>) {
    for night in 0..60 {
        let mut world = world.clone();
        world.date = world.date.plus_days(night);
        let events = world.apply(rite(speaker, spirit)).unwrap();
        let said = events
            .iter()
            .any(|e| matches!(e, Event::RiteSpoken { correct: c, .. } if *c == correct));
        if said {
            return (world, events);
        }
    }
    panic!("60 nights and never correct: {correct}");
}

// ---- a Kraiark, for a silver ------------------------------------------------------

#[test]
fn a_kraiark_lifts_a_haunt_for_a_silver_and_an_evening_and_teaches_the_litany() {
    let mut world = shipped_world();
    let player = world.player_id().unwrap();
    let whole = sheet(&world, player).max_resilience();
    let first = haunt_by(&mut world, "mahni");
    let second = haunt_by(&mut world, "whyndigo");
    with_coins(&mut world, 40);
    let jhonnohj = beside_the_party(&mut world, "jhonnohj");
    assert!(!sheet(&world, player).litany);
    let (purse, minute) = (world.party_purse(), world.absolute_minute());

    world.apply(Command::Interact { person: jhonnohj }).unwrap();
    let line = the_offer(&world, jhonnohj).expect("he offers it");
    let events = world.apply(Command::Say { line }).unwrap();
    let ended = |s: u32| {
        let is = |e: &Event| matches!(e, Event::HauntEnded { spirit, .. } if *spirit == s);
        events.iter().any(is)
    };
    assert!(ended(first) && !ended(second), "one spirit for a silver");
    assert!(events.contains(&Event::LitanyTaught { person: jhonnohj }));
    assert!(sheet(&world, player).litany);
    assert_eq!(world.party_purse(), purse - 20);
    assert_eq!(world.absolute_minute(), minute + 3 * 60);
    assert_eq!(world.conversation, None, "the evening has passed");

    // A daemon's spirit too, and it always works.
    beside_the_party(&mut world, "jhonnohj");
    world.apply(Command::Interact { person: jhonnohj }).unwrap();
    let line = the_offer(&world, jhonnohj).expect("one is left");
    let events = world.apply(Command::Say { line }).unwrap();
    assert!(!events.contains(&Event::LitanyTaught { person: jhonnohj }));
    assert!(world.haunts.is_empty());
    assert_eq!(sheet(&world, player).max_resilience(), whole);
    beside_the_party(&mut world, "jhonnohj");
    assert_eq!(the_offer(&world, jhonnohj), None);
}

#[test]
fn an_empty_purse_or_the_wrong_priest_lifts_nothing() {
    let mut haunted = shipped_world();
    haunt_by(&mut haunted, "mahni");
    with_coins(&mut haunted, 10);
    let offered = |key: &str, change: &dyn Fn(&mut World, PersonId)| {
        let mut world = haunted.clone();
        let id = beside_the_party(&mut world, key);
        change(&mut world, id);
        the_offer(&world, id).is_some()
    };
    assert!(offered("jhonnohj", &|_, _| ()));
    assert!(!offered("jhonnohj", &|w, _| empty_the_purse(w)), "no coin");
    assert!(!offered("saelis", &|_, _| ()), "never taught the litany");
    let wordless = |w: &mut World, _| {
        for person in w.people.iter_mut().filter(|p| p.in_party) {
            let sheet = person.sheet.as_mut().unwrap();
            sheet.tongues = vec![Tongue::Kamloran];
            sheet.learning.clear();
        }
    };
    assert!(!offered("jhonnohj", &wordless), "no tongue to ask in");
    let unfrocked = |w: &mut World, person| {
        let (faction, role) = (FactionId::ECUMENCI, RoleId::new(RoleId::KRAIARK));
        let command = Command::RemoveRole {
            faction,
            role,
            person,
        };
        w.apply(command).unwrap();
    };
    assert!(!offered("jhonnohj", &unfrocked), "no longer a Kraiark");
    let joins = |w: &mut World, id: PersonId| w.people[id.index()].in_party = true;
    assert!(!offered("jhonnohj", &joins), "a companion does it in camp");
    let unhaunted = |w: &mut World, _| w.haunts.clear();
    assert!(!offered("jhonnohj", &unhaunted), "nothing to lift");
}

// ---- in camp ----------------------------------------------------------------------

#[test]
fn a_haunt_from_an_old_save_can_be_lifted_both_ways() {
    let (world, _, jhonnohj, spirit) = camp_with_jhonnohj();
    let saved = world.to_ron().unwrap();
    assert!(!saved.contains("rite_night"), "as saves were before");
    let old = World::from_ron(&saved).unwrap();
    let (after, events) = until(&old, jhonnohj, spirit, true);
    assert!(after.haunts.is_empty());
    assert_eq!(fights_begun(&events), 0);

    let mut old = old;
    with_coins(&mut old, 10);
    old.camped = false;
    old.people[jhonnohj.index()].in_party = false;
    beside_the_party(&mut old, "jhonnohj");
    old.apply(Command::Interact { person: jhonnohj }).unwrap();
    let line = the_offer(&old, jhonnohj).unwrap();
    old.apply(Command::Say { line }).unwrap();
    assert!(old.haunts.is_empty());
}

#[test]
fn a_rested_kraiark_is_sure_in_camp_and_the_player_is_worse_over_themselves() {
    let (mut world, player, jhonnohj, spirit) = camp_with_jhonnohj();
    for id in [player, jhonnohj] {
        let sheet = sheet_mut(&mut world, id);
        sheet.learn_litany();
        if !sheet.tongues.contains(&Tongue::Yhlgori) {
            sheet.tongues.push(Tongue::Yhlgori);
        }
        sheet.resilience_max = 100;
        sheet.resilience = 100;
        sheet.fatigue = 100;
    }
    let sure = world.camp_rite(jhonnohj, spirit).unwrap();
    assert_eq!(sure.odds.chance, 100);
    let mine = world.camp_rite(player, spirit).unwrap();
    assert_eq!(mine.odds.chance, 90 - RITE_OVER_SELF);
    assert_eq!(
        mine.odds.to_string(),
        "70% to speak the rite. It is harder over yourself."
    );
    let order: Vec<CampRite> = world.camp_rites();
    assert_eq!(order, [sure, mine], "the surest first");
}

#[test]
fn a_correct_rite_in_camp_ends_the_haunt_and_the_player_learns_it_by_hearing() {
    let (world, player, jhonnohj, spirit) = camp_with_jhonnohj();
    let hour = world.hour;
    let (after, events) = until(&world, jhonnohj, spirit, true);
    assert_eq!(after.hour, hour, "it costs no time");
    assert!(after.haunts.is_empty() && after.fight.is_none());
    assert!(events.contains(&Event::LitanyTaught { person: jhonnohj }));
    assert!(sheet(&after, player).litany);
}

#[test]
fn a_mistake_wakes_only_that_spirit_and_opens_one_fight() {
    let (mut world, _, jhonnohj, first) = camp_with_jhonnohj();
    world.camped = false;
    let second = haunt_by(&mut world, "mahni");
    world.camped = true;
    barely_able(&mut world, jhonnohj);
    let (mut after, events) = until(&world, jhonnohj, first, false);
    assert_eq!(fights_begun(&events), 1);
    let active = after.fight.as_ref().unwrap();
    assert!(matches!(active.cause, FightCause::Haunt { .. }));
    let awake: Vec<u32> = active.haunters.values().copied().collect();
    assert_eq!(awake, [first]);
    assert_eq!(after.haunt(second).unwrap().state, HauntState::Dormant);
    let again = after.apply(rite(jhonnohj, first));
    assert_eq!(again, Err(CommandError::InFight));

    // Beaten without a rite, it is quiet again, and time opens no more fights.
    for f in after.fight.as_mut().unwrap().fight.fighters.values_mut() {
        if f.side != Side::PARTY {
            f.health = 0;
            f.standing = Standing::Downed;
        }
    }
    let plans = BTreeMap::new();
    after.apply(Command::SubmitPlans { plans }).unwrap();
    assert!(after.fight.is_none());
    assert_eq!(after.haunts.len(), 2);

    // That spirit has heard its one rite tonight, before midnight and after.
    let tired = Err(CommandError::RiteTriedTonight);
    assert_eq!(after.apply(rite(jhonnohj, first)), tired);
    assert!(after.camp_rites().iter().all(|r| r.spirit == second));
    let events = after.apply(Command::Wait { hours: 2 }).unwrap();
    assert_eq!(fights_begun(&events), 0);
    assert_eq!(after.hour, 1);
    assert_eq!(after.apply(rite(jhonnohj, first)), tired);
    after.apply(Command::Wait { hours: 12 }).unwrap();
    assert!(after.camp_rite(jhonnohj, first).is_ok(), "a new night");
}

#[test]
fn the_roll_is_the_same_for_the_same_spirit_and_night() {
    let (mut world, _, jhonnohj, spirit) = camp_with_jhonnohj();
    barely_able(&mut world, jhonnohj);
    let once = world.clone().apply(rite(jhonnohj, spirit)).unwrap();
    let rng = world.rng.clone();
    assert_eq!(world.apply(rite(jhonnohj, spirit)).unwrap(), once);
    assert_eq!(world.rng, rng, "the world's own stream is untouched");
}

#[test]
fn a_rite_in_camp_is_refused_with_the_reason_and_changes_nothing() {
    let (world, player, jhonnohj, spirit) = camp_with_jhonnohj();
    let refused = |change: &dyn Fn(&mut World), command: Command| {
        let mut world = world.clone();
        change(&mut world);
        let before = world.clone();
        let error = world.apply(command).unwrap_err();
        assert_eq!(world, before);
        error
    };
    assert_eq!(
        refused(&|w| w.camped = false, rite(jhonnohj, spirit)),
        CommandError::NotCamped
    );
    assert_eq!(
        refused(&|_| (), rite(jhonnohj, 99)),
        CommandError::UnknownHaunt(99)
    );
    assert_eq!(
        refused(&|_| (), rite(player, spirit)),
        CommandError::DoesNotKnowLitany(player)
    );
    let drakos = world.person_by_key("drakos").unwrap();
    assert_eq!(
        refused(&|_| (), rite(drakos, spirit)),
        CommandError::NotInParty(drakos)
    );

    // A daemon answers only to a Kraiark, in camp too.
    let mut world = world.clone();
    world.camped = false;
    let daemon = haunt_by(&mut world, "whyndigo");
    world.camped = true;
    sheet_mut(&mut world, player).learn_litany();
    assert_eq!(
        world.apply(rite(player, daemon)),
        Err(CommandError::RiteUnheard(RiteUnmoved::NeedsKraiark))
    );
    assert!(world.camp_rite(jhonnohj, daemon).is_ok());
    assert!(world.camp_rite(player, spirit).is_ok());
}

#[test]
fn a_rite_can_be_spoken_in_a_camp_on_the_road() {
    let (mut world, _, jhonnohj, spirit) = camp_with_jhonnohj();
    world.camped = false;
    world.hour = 8;
    let to = world.find_place("yhlgrym").unwrap();
    let to = world.shortest_route(world.party_at, to).unwrap().stops[0];
    let time = varif_core::GameMinutes::from_hours(1);
    world.apply(Command::Travel { to, time }).unwrap();
    assert!(world.journey.is_some());
    world.fight = None;
    world.apply(Command::MakeCamp).unwrap();
    world.fight = None;
    assert!(world.apply(rite(jhonnohj, spirit)).is_ok());
}

/// Speaking the reversal in earnest is what Yhlgori asks of a Scholar: the
/// player's own rite, correct, once they are fluent.
#[test]
fn the_players_own_rite_in_camp_is_the_task_of_yhlgori() {
    let (mut world, player, jhonnohj, spirit) = camp_with_jhonnohj();
    let me = sheet_mut(&mut world, player);
    me.learn_litany();
    me.set_tongue_level(Tongue::Yhlgori, 6);
    let done = |world: &World, speaker, correct| {
        let (after, _) = until(world, speaker, spirit, correct);
        after.library.tasks.contains(&Tongue::Yhlgori)
    };
    assert!(done(&world, player, true));
    assert!(!done(&world, player, false));
    assert!(!done(&world, jhonnohj, true));
    sheet_mut(&mut world, player).set_tongue_level(Tongue::Yhlgori, 5);
    assert!(!done(&world, player, true));
}
