//! "The Mountain", Ythinyx's own quest (plan track T12), played at the fire
//! to both of its endings.

mod common;
use common::own_quest::{self, camp_with, like, move_near, nights, who};
use varif_core::{world::Leaguestone, Command, Event, Outcome, Reason, World};

const QUEST: &str = "ythinyx-mountain";
const HER: &str = "ythinyx";
const STONE: &str = "Ythinyx's Stone";
const WAIT: &str = "say nothing";

fn stage(world: &World) -> &str {
    own_quest::stage(world, QUEST)
}

fn sit(world: &mut World, answers: &[&str]) {
    own_quest::sit(world, HER, answers);
}

fn ready(world: &World, talk: &str) -> bool {
    let mut pool = world.talks().talks.iter();
    world.talk_is_ready(pool.find(|one| one.key == talk).unwrap())
}

/// She has asked, and the player has said yes.
fn agreed() -> World {
    let mut world = camp_with(HER, "yhlgrym");
    sit(&mut world, &["Ask.", "We'll stop."]);
    assert_eq!(stage(&world), "stops");
    world
}

/// Goes to each of the three and gives her that answer there.
fn stop_at_all(world: &mut World, answers: [&str; 3]) {
    let [falls, stone, atzhaim] = answers;
    // Clear of every town, by a stone put up here.
    move_near(world, "sthepenhall");
    nights(world, 1);
    let road = world.journey.unwrap();
    let (a, b, at) = (road.from, road.to, road.walked);
    world.leaguestones.push(Leaguestone { a, b, at });
    sit(world, &[stone]);
    move_near(world, "falls");
    nights(world, 1);
    sit(world, &[falls]);
    move_near(world, "atzhaim");
    nights(world, 1);
    assert_eq!(stage(world), "stops");
    sit(world, &[atzhaim]);
}

fn gone(world: &World) {
    assert_eq!(stage(world), "gone");
    let her = world.person(who(world, HER)).unwrap();
    assert!(her.out_of_sight && !her.in_party);
    let left = Outcome::Other("she was gone one morning".to_string());
    assert_eq!(world.quest_state(QUEST).unwrap().outcome, Some(left));
    assert_eq!(stones(world), 1);
}

fn stones(world: &World) -> usize {
    let player = world.player_id().unwrap();
    let sheet = world.people[player.index()].sheet.as_ref().unwrap();
    let kept = sheet.inventory.iter().filter(|item| item.name == STONE);
    kept.count()
}

/// It takes her regard and the mountain in sight, and it can wait.
#[test]
fn she_asks_within_sight_of_the_mountain() {
    let mut world = camp_with(HER, "yhlgrym");
    assert!(ready(&world, QUEST));
    like(&mut world, HER, 60);
    assert!(!ready(&world, QUEST));
    like(&mut world, HER, 70);
    sit(&mut world, &["I can't promise", "Ask, then.", "Not now"]);
    assert_eq!(stage(&world), "waiting");
    nights(&mut world, 1);
    assert!(ready(&world, QUEST));
    sit(&mut world, &["Ask.", "We'll stop."]);
    assert_eq!(stage(&world), "stops");
}

/// Each place has its own evening, once.
#[test]
fn she_stops_once_at_each() {
    let mut world = agreed();
    nights(&mut world, 1);
    move_near(&mut world, "falls");
    assert!(ready(&world, "ythinyx-stop-falls"));
    assert!(!ready(&world, "ythinyx-stop-atzhaim"));
    sit(&mut world, &[WAIT]);
    nights(&mut world, 1);
    assert!(!ready(&world, "ythinyx-stop-falls"));
    assert_eq!(stage(&world), "stops");
}

#[test]
fn asked_to_stay_she_stays() {
    // Asking once is forgiven.
    for answers in [[WAIT; 3], [WAIT, "Why here?", WAIT]] {
        let mut world = agreed();
        stop_at_all(&mut world, answers);
        assert_eq!(stage(&world), "after");
        nights(&mut world, 1);
        sit(&mut world, &["Stay."]);
        assert_eq!(stage(&world), "stayed");
        nights(&mut world, 2);
        let her = world.person(who(&world, HER)).unwrap();
        assert!(her.in_party);
        assert_eq!(her.follows_for, Some(Reason::Bond));
        assert_eq!(stones(&world), 0);
    }
}

#[test]
fn anything_else_and_she_is_gone_in_the_morning() {
    for answer in ["Go, if you need to.", "What did we stop for?"] {
        let mut world = agreed();
        stop_at_all(&mut world, [WAIT; 3]);
        nights(&mut world, 1);
        sit(&mut world, &[answer]);
        assert_eq!(stage(&world), "leaving");
        let events = nights(&mut world, 1);
        let went = |e: &Event| matches!(e, Event::WentOnAlone { .. });
        assert!(events.iter().any(went), "{events:?}");
        gone(&world);
    }
}

#[test]
fn asked_twice_she_does_not_wait_to_be_asked_to_stay() {
    let mut world = agreed();
    stop_at_all(&mut world, ["Tell me why", "Why here?", WAIT]);
    assert_eq!(stage(&world), "leaving");
    nights(&mut world, 1);
    gone(&world);
}

/// She waits for a yes to be kept, and for company on the last evening, but
/// not for ever.
#[test]
fn she_does_not_wait_for_ever() {
    let mut world = agreed();
    nights(&mut world, 40);
    gone(&world);

    let mut world = agreed();
    stop_at_all(&mut world, [WAIT; 3]);
    nights(&mut world, 7);
    gone(&world);
}

/// A death in the meantime closes it.
#[test]
fn it_ends_with_her() {
    let mut world = agreed();
    let person = who(&world, HER);
    world.apply(Command::Kill { person, by: None }).unwrap();
    let outcome = &world.quest_state(QUEST).unwrap().outcome;
    assert_eq!(outcome, &Some(Outcome::Failed));
}
