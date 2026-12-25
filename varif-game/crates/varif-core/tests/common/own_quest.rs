//! Playing a companion's own quest: a camp with them in it, sitting with them,
//! and the nights that pass.

use varif_core::{
    load_world_with_quests, read_quests_dir, Answer, Command, DebugCommand, Event, GameMinutes,
    Item, ItemType, PersonId, World,
};

pub fn debug(world: &mut World, command: DebugCommand) -> Vec<Event> {
    world.apply(Command::Debug(command)).unwrap()
}

pub fn who(world: &World, key: &str) -> PersonId {
    world.person_by_key(key).unwrap()
}

pub fn stage<'a>(world: &'a World, quest: &str) -> &'a str {
    &world.quest_state(quest).unwrap().stage
}

pub fn like(world: &mut World, key: &str, index: u32) {
    let person = who(world, key);
    let command = Command::SetAttitude { person, index };
    world.apply(command).unwrap();
}

/// A camp just out of `near` with this companion, who thinks well of the
/// player.
pub fn camp_with(key: &str, near: &str) -> World {
    let factions = include_str!("../../../../data/factions.ron");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/quests");
    let quests = read_quests_dir(&dir).unwrap();
    let people = super::people();
    let mut world =
        load_world_with_quests(super::FIRST_LEG, Some(factions), &people, &quests).unwrap();
    super::without_encounters(&mut world);
    let person = who(&world, key);
    if !world.person(person).unwrap().in_party {
        debug(&mut world, DebugCommand::JoinParty { person });
    }
    let to = world.find_place("falls").unwrap();
    let time = GameMinutes::from_hours(1);
    world.apply(Command::Travel { to, time }).unwrap();
    move_near(&mut world, near);
    debug(&mut world, DebugCommand::Provision { days: 60 });
    // Enough for every payday of whoever follows for a wage.
    let person = world.player_id().unwrap();
    let item = Item::supply(ItemType::Copper, 1000);
    debug(&mut world, DebugCommand::GiveItem { person, item });
    like(&mut world, key, 70);
    world.apply(Command::MakeCamp).unwrap();
    world
}

/// Puts the party at the start of the road from `place`.
pub fn move_near(world: &mut World, place: &str) {
    let near = world.find_place(place).unwrap();
    let road = world.journey.as_mut().unwrap();
    road.from = near;
    road.walked = Default::default();
}

/// Spends the evening on `key`, giving these answers in turn.
pub fn sit(world: &mut World, key: &str, answers: &[&str]) {
    let person = who(world, key);
    world.apply(Command::SitWith { person }).unwrap();
    for answer in answers {
        let options = world.dialogue_options(world.conversation.unwrap());
        let line = options
            .iter()
            .position(|o| o.text.contains(answer))
            .unwrap_or_else(|| panic!("no answer has {answer:?}: {options:?}"));
        world.apply(Command::Say { line }).unwrap();
    }
    if world.conversation.is_some() {
        world.apply(Command::EndConversation).unwrap();
    }
}

/// Sleeps this many nights in camp, with an evening to spend after the last.
/// Whoever asks to leave is let go.
pub fn nights(world: &mut World, nights: u32) -> Vec<Event> {
    let mut events = Vec::new();
    for _ in 0..nights {
        if world.asking.is_some() {
            let answer = Command::AnswerCompanion(Answer::LetGo);
            events.extend(world.apply(answer).unwrap());
        }
        let before = world.absolute_minute();
        events.extend(world.apply(Command::Rest).unwrap());
        assert!(world.absolute_minute() > before, "nobody slept: {events:?}");
        world.apply(Command::Wait { hours: 14 }).unwrap();
        if !world.camped {
            events.extend(world.apply(Command::MakeCamp).unwrap());
        }
    }
    events
}
