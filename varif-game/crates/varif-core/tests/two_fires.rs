//! "Two Fires", the quest between Jhonnohj and Bleyk (plan track T12): the
//! second fire, and each way it is settled.

mod common;
use common::own_quest::{self, camp_with, debug, like, nights, who};
use std::collections::BTreeMap;
use std::sync::OnceLock;
use varif_core::{
    parse_world_file, plan_camp, Command, DebugCommand, Distance, Event, ItemType, Outcome, World,
    WorldCell, WorldGen, WorldMaps,
};

const QUEST: &str = "two-fires";
const PRIEST: &str = "jhonnohj";
const KNIGHT: &str = "bleyk";

fn stage(world: &World) -> &str {
    own_quest::stage(world, QUEST)
}

fn join(world: &mut World, key: &str) {
    let person = who(world, key);
    debug(world, DebugCommand::JoinParty { person });
}

/// The two have made camp together for the first time, and each thinks this
/// well of the player.
fn together(priest: u32, knight: u32) -> World {
    let mut world = camp_with(PRIEST, "yhlgrym");
    assert_eq!(stage(&world), "waiting");
    strike(&mut world);
    join(&mut world, KNIGHT);
    assert_eq!(stage(&world), "waiting", "they have not made camp yet");
    like(&mut world, PRIEST, priest);
    like(&mut world, KNIGHT, knight);
    debug(&mut world, DebugCommand::Provision { days: 60 });
    world.apply(Command::MakeCamp).unwrap();
    assert_eq!(stage(&world), "apart");
    world
}

/// The player has heard both of them out.
fn heard(priest: u32, knight: u32) -> World {
    let mut world = together(priest, knight);
    let answers = ["What is it between", "What about it", "You buried them"];
    own_quest::sit(&mut world, PRIEST, &answers);
    nights(&mut world, 1);
    let answers = ["against him", "What happened", "Who did it"];
    own_quest::sit(&mut world, KNIGHT, &answers);
    nights(&mut world, 1);
    world
}

fn ended(world: &World, key: &str, outcome: Outcome) {
    assert_eq!(stage(world), key);
    assert_eq!(world.quest_state(QUEST).unwrap().outcome, Some(outcome));
}

fn other(how: &str) -> Outcome {
    Outcome::Other(how.to_string())
}

fn with_us(world: &World, key: &str) -> bool {
    world.person(who(world, key)).unwrap().in_party
}

fn regard(world: &World, key: &str) -> u32 {
    world.standing(who(world, key)).unwrap().attitude
}

/// The fire each of the two sits at in a camp pitched here.
fn fires(world: &World) -> (WorldCell, WorldCell) {
    let seats = world.camp_seats();
    let at = |key| {
        let id = who(world, key);
        seats.iter().find(|seat| seat.person == id).unwrap().fire
    };
    (at(PRIEST), at(KNIGHT))
}

/// The ground, read once.
fn ground(world: &World) -> &'static WorldGen {
    static GROUND: OnceLock<WorldGen> = OnceLock::new();
    GROUND.get_or_init(|| {
        let maps = WorldMaps::from_parts(
            include_bytes!("../../../data/world/maps/height.png"),
            include_str!("../../../data/world/maps/height.ron"),
            include_bytes!("../../../data/world/maps/biome.png"),
            include_str!("../../../data/world/maps/biome.ron"),
            include_str!("../../../data/world/maps/biome_table.ron"),
        )
        .unwrap();
        let file = parse_world_file(common::FIRST_LEG).unwrap();
        WorldGen::new(world.game_seed(), &file, maps)
    })
}

/// Takes down whatever camp there is and pitches one laid out for whoever
/// there is.
fn pitch(world: &mut World) {
    strike(world);
    let road = world.journey.as_mut().unwrap();
    road.walked = Distance::from_walk_minutes(120);
    let layout = plan_camp(world, ground(world), None).unwrap();
    world.apply(Command::PitchCamp { layout }).unwrap();
}

fn strike(world: &mut World) {
    world.camped = false;
    world.camp = None;
}

fn wood(world: &World) -> u32 {
    let packs = world.people.iter().filter(|person| person.in_party);
    let items = packs.flat_map(|person| &person.sheet.as_ref().unwrap().inventory);
    let wood = items.filter(|item| item.item_type == ItemType::Wood);
    wood.map(|item| item.count).sum()
}

fn pitched(priest: u32, knight: u32) -> World {
    let mut world = together(priest, knight);
    pitch(&mut world);
    world
}

#[test]
fn three_people_light_two_fires_when_two_of_them_are_these() {
    let mut world = pitched(70, 70);
    let camp = world.camp.clone().unwrap();
    assert_eq!(camp.fires.len(), 2);
    let (priest, knight) = fires(&world);
    assert_ne!(priest, knight);
    assert_eq!(world.camp_seats().len(), world.mouths() as usize);

    // The second burns wood of its own.
    assert_eq!(world.fires_lit(), 2);
    let before = wood(&world);
    nights(&mut world, 1);
    assert_eq!(wood(&world), before - 2);

    // With either of them gone there is one again.
    let person = who(&world, KNIGHT);
    debug(&mut world, DebugCommand::LeaveParty { person });
    assert_eq!(world.fires_lit(), 1);
}

/// However many there are, and whatever they think of the player, the two are
/// at different fires, everyone sits, and nobody sits on anybody.
#[test]
fn they_are_at_different_fires_in_a_company_of_any_size() {
    let others = ["donold", "maikah-umbryhelm", "lukrun", "ythinyx"];
    let extra = ["hest", "syla", "mael", "bren", "pell", "haskel", "iorvyn"];
    let mut world = together(50, 50);
    strike(&mut world);
    let mut sizes = BTreeMap::new();
    for key in others.into_iter().chain(extra) {
        if !with_us(&world, key) {
            join(&mut world, key);
        }
        debug(&mut world, DebugCommand::Provision { days: 5 });
        for (priest, knight) in [(100, 100), (100, 0), (0, 100), (0, 0), (50, 51)] {
            let mut world = world.clone();
            like(&mut world, PRIEST, priest);
            like(&mut world, KNIGHT, knight);
            pitch(&mut world);
            let (one, other) = fires(&world);
            let people = world.mouths();
            assert_ne!(one, other, "{people} people, {priest} and {knight}");
            let seats = world.camp_seats();
            assert_eq!(seats.len(), people as usize);
            assert_eq!(Some(seats[0].person), world.player_id());
            let mut cells: Vec<_> = seats.iter().map(|seat| seat.at).collect();
            cells.sort();
            cells.dedup();
            assert_eq!(cells.len(), people as usize, "one to a seat");
            sizes.insert(people, world.camp.unwrap().fires.len());
        }
    }
    let most = *sizes.keys().last().unwrap();
    assert!(most > 8, "never a company for two fires: {sizes:?}");
    assert!(sizes.values().all(|&fires| fires == 2), "{sizes:?}");
}

#[test]
fn the_priest_owns_to_it_and_they_sit_at_one_fire() {
    let mut world = heard(70, 70);
    pitch(&mut world);
    let answers = [
        "Bleyk went back",
        "Go over there",
        "Go with him",
        "Wait",
        "Wait",
        "Wait",
        "Sit down between",
    ];
    let before = (regard(&world, PRIEST), regard(&world, KNIGHT));
    own_quest::sit(&mut world, PRIEST, &answers);
    ended(&world, "one-fire", Outcome::Succeeded);
    assert_eq!(regard(&world, PRIEST), before.0 + 5);
    // Bleyk likes to see a thing finished, too.
    assert_eq!(regard(&world, KNIGHT), before.1 + 10);
    // That same evening, in the camp that was laid for two.
    assert_eq!(world.fires_lit(), 1);
    let (priest, knight) = fires(&world);
    assert_eq!(priest, knight);
    assert_eq!(world.camp_seats().len(), world.mouths() as usize);

    pitch(&mut world);
    assert_eq!(world.camp.as_ref().unwrap().fires.len(), 1);
    let mut pool = world.talks().talks.iter();
    let after = pool.find(|talk| talk.key == "two-fires-after").unwrap();
    assert!(world.talk_is_ready(after));
}

/// He has to think well of the player to be that brave.
#[test]
fn the_priest_may_not_dare() {
    let mut world = heard(50, 50);
    own_quest::sit(&mut world, PRIEST, &["Bleyk went back", "Go over there"]);
    assert_eq!(stage(&world), "apart");
}

/// Telling it for him settles it too, and he minds.
#[test]
fn the_player_can_tell_it_for_him() {
    let mut world = heard(50, 50);
    let answers = [
        "It was Jhonnohj",
        "He brought a spade",
        "Wait",
        "I know you did",
        "Sit down between",
    ];
    let before = regard(&world, PRIEST);
    own_quest::sit(&mut world, KNIGHT, &answers);
    ended(&world, "one-fire", Outcome::Succeeded);
    assert_eq!(regard(&world, PRIEST), before - 10);
}

#[test]
fn the_player_can_send_either_away() {
    for (deed, gone, stays) in [
        ("jhonnohj-goes", PRIEST, KNIGHT),
        ("bleyk-goes", KNIGHT, PRIEST),
    ] {
        let mut world = together(70, 70);
        let command = Command::DoAtNight {
            quest: QUEST.to_string(),
            deed: deed.to_string(),
        };
        let page = world.evening_page().unwrap();
        assert!(page.choices.iter().any(|choice| choice.command == command));
        let events = world.apply(command).unwrap();
        assert!(events.iter().any(|e| matches!(e, Event::Dismissed { .. })));
        let sent = if gone == PRIEST {
            "jhonnohj-sent"
        } else {
            "bleyk-sent"
        };
        ended(&world, sent, other("you sent one of them away"));
        assert!(!with_us(&world, gone) && with_us(&world, stays));

        // Nothing was settled, so if they are both back there are two again.
        assert_eq!(world.fires_lit(), 1);
        join(&mut world, gone);
        assert_eq!(world.fires_lit(), 2);
    }
}

/// Left alone, one of them goes: Bleyk, unless he thinks well of the player.
#[test]
fn left_alone_one_of_them_goes() {
    for (knight, gone, end) in [(70, PRIEST, "jhonnohj-left"), (50, KNIGHT, "bleyk-left")] {
        let mut world = together(70, knight);
        let mut warned = false;
        for _ in 0..14 {
            if world.quest_state(QUEST).unwrap().is_over() {
                break;
            }
            like(&mut world, KNIGHT, knight);
            nights(&mut world, 1);
            warned |= stage(&world) == "wearing";
        }
        assert!(warned, "nobody said that it was coming");
        ended(&world, end, other("one of them left"));
        assert!(!with_us(&world, gone));
    }
}

/// One of them parting with the player in some other way is an end of it too.
#[test]
fn it_ends_when_one_of_them_is_dismissed() {
    for gone in [PRIEST, KNIGHT] {
        let mut world = together(70, 70);
        let person = who(&world, gone);
        debug(&mut world, DebugCommand::LeaveParty { person });
        ended(&world, "parted", other("one of them left"));
    }
}

/// While one waits at a camp somewhere else, the days don't count.
#[test]
fn it_waits_while_they_are_apart() {
    let mut world = together(70, 70);
    let away = who(&world, KNIGHT);
    world.people[away.index()].in_party = false;
    world.people[away.index()].at_camp = true;
    let before = world.quest_state(QUEST).unwrap().stage_minutes;
    world.apply(Command::Wait { hours: 24 }).unwrap();
    assert_eq!(stage(&world), "apart");
    assert_eq!(world.quest_state(QUEST).unwrap().stage_minutes, before);
}
