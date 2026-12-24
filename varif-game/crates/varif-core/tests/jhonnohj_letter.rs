//! "The Letter", Jhonnohj's own quest (plan track T12), played at the fire
//! to each of its endings, and what a quest can do in an evening.

mod common;
use common::own_quest::{self, debug, nights, who};
use varif_core::{
    Command, CommandError, DebugCommand, Event, GameSave, ItemType, Outcome, PersonId, Reason,
    TerrainEdits, World,
};

const QUEST: &str = "jhonnohj-letter";
const LETTER: &str = "Jhonnohj's Letter";

fn jhonnohj(world: &World) -> PersonId {
    who(world, "jhonnohj")
}

fn stage(world: &World) -> &str {
    own_quest::stage(world, QUEST)
}

fn regard(world: &World) -> u32 {
    world.standing(jhonnohj(world)).unwrap().attitude
}

fn like(world: &mut World, index: u32) {
    own_quest::like(world, "jhonnohj", index);
}

fn camp() -> World {
    own_quest::camp_with("jhonnohj", "atzhaim")
}

fn sit(world: &mut World, answers: &[&str]) {
    own_quest::sit(world, "jhonnohj", answers);
}

fn seal() -> Command {
    Command::DoAtNight {
        quest: QUEST.to_string(),
        deed: "seal".to_string(),
    }
}

fn offered(world: &World) -> bool {
    let page = world.evening_page().unwrap();
    page.choices.iter().any(|choice| choice.command == seal())
}

fn alone(world: &World) {
    assert_eq!(stage(world), "alone");
    let person = world.person(jhonnohj(world)).unwrap();
    assert!(person.out_of_sight && !person.in_party && !person.recruitable);
    let north = Outcome::Other("he went north alone".to_string());
    assert_eq!(world.quest_state(QUEST).unwrap().outcome, Some(north));
}

/// Shown the letter and left to himself.
fn let_be() -> World {
    let mut world = camp();
    sit(&mut world, &["your own business"]);
    assert_eq!(stage(&world), "let-be");
    world
}

fn pressed() -> World {
    let mut world = camp();
    sit(&mut world, &["Who is it for?", "Who gave it to you?"]);
    assert_eq!(stage(&world), "guarded");
    world
}

/// The morning after the seal was broken.
fn found_out() -> World {
    let mut world = let_be();
    nights(&mut world, 1);
    let events = world.apply(seal()).unwrap();
    let told = |e: &Event| matches!(e, Event::DoneAtNight { says } if says.contains("Keep him"));
    assert!(events.iter().any(told), "{events:?}");
    assert_eq!(stage(&world), "broken");
    nights(&mut world, 1);
    assert_eq!(stage(&world), "found");
    world
}

/// It takes his regard, and Atzhaim close by.
#[test]
fn he_shows_it_to_those_he_thinks_well_of_near_atzhaim() {
    let talk = |world: &World| {
        let pool = world.talks().talks.iter();
        let letter = pool.clone().find(|talk| talk.key == QUEST).unwrap();
        world.talk_is_ready(letter)
    };
    let mut world = camp();
    assert!(talk(&world));
    assert!(!offered(&world), "nobody knows of a letter yet");
    like(&mut world, 60);
    assert!(!talk(&world));
    like(&mut world, 61);
    assert!(talk(&world));
    let far = world.find_place("sthepenhall").unwrap();
    let road = world.journey.as_mut().unwrap();
    (road.from, road.to) = (far, far);
    assert!(!talk(&world));
}

#[test]
fn left_alone_he_asks_the_player_to_carry_it() {
    let mut world = let_be();
    assert!(!world.quest_state(QUEST).unwrap().stage.is_empty());
    nights(&mut world, 4);
    assert_eq!(stage(&world), "ready");
    sit(&mut world, &["What do you want", "I'll carry it."]);
    assert_eq!(stage(&world), "trusted");
    assert_eq!(
        world.quest_state(QUEST).unwrap().outcome,
        Some(Outcome::Succeeded)
    );
    let person = world.person(jhonnohj(&world)).unwrap();
    assert!(person.in_party);
    assert_eq!(person.follows_for, Some(Reason::Bond));
    let player = world.player_id().unwrap();
    let sheet = world.people[player.index()].sheet.as_ref().unwrap();
    let kept = |item: &&varif_core::Item| item.name == LETTER;
    let letter = sheet.inventory.iter().find(kept).unwrap();
    assert_eq!(letter.item_type, ItemType::Goods);
}

/// Thinking it over leaves the question open for another evening.
#[test]
fn the_offer_can_wait_and_be_refused() {
    let mut world = let_be();
    nights(&mut world, 4);
    sit(&mut world, &["What do you want", "Let me think"]);
    assert_eq!(stage(&world), "ready");
    nights(&mut world, 1);
    sit(&mut world, &["What do you want", "it's your road"]);
    assert_eq!(stage(&world), "leaving");
    let events = nights(&mut world, 1);
    let gone = |e: &Event| matches!(e, Event::WentOnAlone { .. });
    assert!(events.iter().any(gone), "{events:?}");
    alone(&world);
}

#[test]
fn pressed_he_goes_north_unless_it_is_mended() {
    let mut world = pressed();
    let mut mended = world.clone();
    nights(&mut mended, 1);
    sit(&mut mended, &["shouldn't have pressed"]);
    assert_eq!(stage(&mended), "let-be");

    nights(&mut world, 12);
    alone(&world);
}

#[test]
fn he_knows_when_the_seal_is_broken_and_stays_if_told() {
    let mut world = found_out();
    let before = regard(&world);
    sit(&mut world, &["I broke it.", "The bearer does not know"]);
    assert_eq!(stage(&world), "read");
    assert!(regard(&world) < before);
    let person = world.person(jhonnohj(&world)).unwrap();
    assert!(person.in_party);
    assert_eq!(person.follows_for, Some(Reason::Bond));
}

#[test]
fn lied_to_or_ignored_he_goes_north() {
    let world = found_out();
    for answers in [
        vec!["The cold must"],
        vec!["I broke it.", "better that you"],
        vec![],
    ] {
        let mut world = world.clone();
        if !answers.is_empty() {
            sit(&mut world, &answers);
            assert_eq!(stage(&world), "leaving");
        }
        nights(&mut world, 4);
        alone(&world);
    }
}

/// The seal takes the whole evening, and only while he is at the fire.
#[test]
fn a_deed_takes_the_evening_and_the_company_it_needs() {
    let mut world = let_be();
    assert_eq!(world.apply(seal()), Err(CommandError::EveningSpent));
    assert!(!offered(&world));
    nights(&mut world, 1);
    assert!(offered(&world));

    let person = jhonnohj(&world);
    let mut without = world.clone();
    debug(&mut without, DebugCommand::LeaveParty { person });
    assert!(!offered(&without));
    assert_eq!(without.apply(seal()), Err(CommandError::NothingNew));

    let mut mourning = world.clone();
    let donold = mourning.person_by_key("donold").unwrap();
    assert!(mourning.person(donold).unwrap().in_party);
    let kill = Command::Kill {
        person: donold,
        by: None,
    };
    mourning.apply(kill).unwrap();
    assert!(!offered(&mourning));
    assert_eq!(mourning.apply(seal()), Err(CommandError::NothingNew));

    world.apply(seal()).unwrap();
    assert!(world.evening_is_spent() && !offered(&world));
    assert_eq!(world.apply(seal()), Err(CommandError::EveningSpent));
}

/// He is not seen again, a save keeps it so, and nobody waits for him.
#[test]
fn gone_is_gone() {
    let mut world = pressed();
    nights(&mut world, 12);
    alone(&world);
    let person = jhonnohj(&world);
    let save = GameSave::new(&world, None, &TerrainEdits::new());
    let mut again = GameSave::from_ron(&save.to_ron().unwrap()).unwrap().world;
    nights(&mut again, 3);
    alone(&again);
    let person = again.person(person).unwrap();
    assert_eq!(again.current_site_of(person), None);
    assert!(again.asking.is_none());
}
