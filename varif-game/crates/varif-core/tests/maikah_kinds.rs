//! "What Kinds Are There?", Maikah's own quest (plan track T12), played at the
//! fire to both of its endings.

mod common;
use common::own_quest::{self, camp_with, like, move_near, nights, who};
use varif_core::{talks::Happening, weather::SkyState, Event, Outcome, World};

const QUEST: &str = "maikah-kinds";
const HIM: &str = "maikah-umbryhelm";

fn stage(world: &World) -> &str {
    own_quest::stage(world, QUEST)
}

fn sit(world: &mut World, answers: &[&str]) {
    own_quest::sit(world, HIM, answers);
}

fn ready(world: &World, talk: &str) -> bool {
    let mut pool = world.talks().talks.iter();
    world.talk_is_ready(pool.find(|one| one.key == talk).unwrap())
}

fn regard(world: &World) -> u32 {
    world.standing(who(world, HIM)).unwrap().attitude
}

fn agreed() -> World {
    let mut world = camp_with(HIM, "heedhaim");
    sit(
        &mut world,
        &["isn't a stupid", "What do you want", "All right."],
    );
    assert_eq!(stage(&world), "first");
    world
}

/// A robbery, a haunting and a storm, each on a night of its own, with these
/// answers.
fn three(world: &mut World, answers: [&str; 3]) {
    let [robbed, haunted, storm] = answers;
    world.weather_override = Some(SkyState::Clear);
    for (what, answer) in [(Happening::Robbery, robbed), (Happening::Haunting, haunted)] {
        nights(world, 1);
        world.lately.clear();
        world.lately.insert(what, world.absolute_minute());
        sit(world, &[answer]);
        world.lately.clear();
    }
    assert_eq!(stage(world), "third");
    nights(world, 1);
    world.weather_override = Some(SkyState::Storm);
    sit(world, &[storm]);
    world.weather_override = Some(SkyState::Clear);
    assert_eq!(stage(world), "list");
}

const TOLD: [&str; 3] = ["best stories", "shutters closed", "nobody will believe"];
const SHARED: [&str; 3] = [
    "best stories",
    "leave somebody alone",
    "nobody will believe",
];
const MOCKED: [&str; 3] = ["people like you", "eats boys", "sensible people"];

#[test]
fn he_asks_near_heedhaim_and_can_be_put_off() {
    let mut world = camp_with(HIM, "heedhaim");
    assert!(ready(&world, QUEST));
    like(&mut world, HIM, 60);
    assert!(!ready(&world, QUEST));
    like(&mut world, HIM, 70);
    let mut far = world.clone();
    move_near(&mut far, "sthepenhall");
    assert!(!ready(&far, QUEST));
    sit(
        &mut world,
        &["What have you got", "What do you want", "Not tonight"],
    );
    assert_eq!(stage(&world), "waiting");
    nights(&mut world, 1);
    assert!(ready(&world, QUEST));
}

/// Each kind is named once, and only when there is something to name.
#[test]
fn he_asks_once_about_each() {
    let mut world = agreed();
    nights(&mut world, 1);
    world.lately.clear();
    assert!(!ready(&world, "maikah-kind-robbed"));
    let now = world.absolute_minute();
    world.lately.insert(Happening::Robbery, now);
    assert!(ready(&world, "maikah-kind-robbed"));
    sit(&mut world, &["best stories"]);
    assert_eq!(stage(&world), "second");
    assert!(!ready(&world, "maikah-kind-robbed"));
}

#[test]
fn he_goes_home_with_stories() {
    let mut world = agreed();
    three(&mut world, TOLD);
    nights(&mut world, 1);
    sit(&mut world, &["want to think"]);
    assert_eq!(stage(&world), "list");
    nights(&mut world, 1);
    sit(&mut world, &["go home from", "good stories"]);
    assert_eq!(stage(&world), "going");
    let events = nights(&mut world, 1);
    let went = |e: &Event| matches!(e, Event::WentOnAlone { .. });
    assert!(events.iter().any(went), "{events:?}");
    assert_eq!(stage(&world), "home");
    let home = Outcome::Other("he went home with stories".to_string());
    assert_eq!(world.quest_state(QUEST).unwrap().outcome, Some(home));
    let him = world.person(who(&world, HIM)).unwrap();
    assert!(him.out_of_sight && !him.in_party);
}

/// The better answer is there once a kind was named for the company.
#[test]
fn he_stays_for_what_is_not_over() {
    let ours = "The kind with us in it";
    for (named, answer) in [(TOLD, "isn't over yet"), (SHARED, ours)] {
        let mut world = agreed();
        three(&mut world, named);
        nights(&mut world, 1);
        assert_eq!(world.flags.contains("maikah-kinds-us"), answer == ours);
        sit(&mut world, &[answer]);
        assert_eq!(stage(&world), "stayed");
        nights(&mut world, 2);
        assert!(world.person(who(&world, HIM)).unwrap().in_party);
    }
}

#[test]
fn he_minds_being_laughed_at_and_writes_it_down_all_the_same() {
    let mut kind = agreed();
    let mut cruel = kind.clone();
    three(&mut kind, SHARED);
    three(&mut cruel, MOCKED);
    assert!(regard(&cruel) < regard(&kind));
}
