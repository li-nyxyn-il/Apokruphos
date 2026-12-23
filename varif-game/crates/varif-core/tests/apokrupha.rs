//! Apokruphal teachings (levelling, R10): finding one, adhering to it, its
//! own way to rise, being seen, and renouncing it.

use varif_core::{
    beyond_book, load_world, Beyond, Command, CommandError, Condition, DebugCommand, DialogueTree,
    Event, FactionId, PageAct, PersonId, RiteNeeds, SiteId, SiteKind, Tone, World, CHOSEN,
    FAVOURED, FORSAKEN,
};

mod common;
use common::FIRST_LEG;

fn first_leg() -> World {
    let mut world = load_world(FIRST_LEG).expect("the first leg data should load");
    common::without_encounters(&mut world);
    world
}

fn debug(world: &mut World, command: DebugCommand) {
    world.apply(Command::Debug(command)).unwrap();
}

fn set(world: &mut World, beyond: Beyond, standing: i32) {
    debug(world, DebugCommand::SetFavor { beyond, standing });
}

fn adhering(world: &mut World, beyond: Beyond) {
    debug(world, DebugCommand::FindTeaching { beyond });
    world.apply(Command::Adhere { beyond }).unwrap();
}

/// Stands the party in the first krypt on the map, and says whose it is.
fn in_a_krypt(world: &mut World) -> Beyond {
    for (i, place) in world.places.clone().iter().enumerate() {
        for (s, site) in place.sites.iter().enumerate() {
            if site.kind != SiteKind::Temple {
                continue;
            }
            let place = varif_core::PlaceId(i as u32);
            let site = Some(SiteId(s as u32));
            debug(world, DebugCommand::Teleport { place, site });
            if let Some(beyond) = world.krypt_here() {
                return beyond;
            }
        }
    }
    panic!("no krypt on the map");
}

/// Leaves nobody but the party alive, so that nobody can see.
fn nobody_near(world: &mut World) {
    for person in &mut world.people {
        person.dead |= !person.is_player() && !person.in_party;
    }
}

/// Puts `count` people where the party stands.
fn crowd(world: &mut World, count: usize) -> Vec<PersonId> {
    let (at, site) = (world.party_at, world.party_site);
    let mut ids = Vec::new();
    for (i, person) in world.people.iter_mut().enumerate() {
        if person.is_player() || person.in_party || person.sheet.is_none() {
            continue;
        }
        if ids.len() < count {
            person.dead = false;
            person.schedule = Default::default();
            person.stay = None;
            (person.at, person.site) = (at, site);
            ids.push(PersonId(i as u32));
        } else {
            person.dead = true;
        }
    }
    ids
}

fn midnight(world: &mut World) {
    (world.hour, world.minute) = (0, 0);
}

fn noon(world: &mut World) {
    (world.hour, world.minute) = (12, 0);
}

/// Puts a hub before `key` with one choice that runs `actions`.
fn offer(world: &mut World, key: &str, actions: &str) -> PersonId {
    let id = world.person_by_key(key).unwrap();
    let tree = format!(
        "(entries: [(when: Always, node: \"a\")], nodes: [
            (key: \"a\", line: \"Well?\", hub: true, choices: [
                (text: \"Do it.\", actions: [{actions}], next: Some(\"b\"))]),
            (key: \"b\", line: \"So.\"),
        ])"
    );
    let tree: DialogueTree = ron::from_str(&tree).unwrap();
    world.people[id.index()].tree = Some(tree);
    varif_core::stand_before(world, id);
    id
}

/// Does a grave act in a talk, past its warning.
fn do_grave_act(world: &mut World, act: &str) {
    let person = offer(world, "hest", &format!("GraveAct(\"{act}\")"));
    world.apply(Command::Interact { person }).unwrap();
    for _ in 0..2 {
        world.apply(Command::Say { line: 0 }).unwrap();
    }
    world.apply(Command::EndConversation).unwrap();
}

#[test]
fn every_beyond_has_one_teaching_and_its_keys_are_good() {
    let mut keys = std::collections::BTreeSet::new();
    for beyond in Beyond::ALL {
        let teaching = beyond.teaching();
        for act in &teaching.embraces {
            let of = beyond_book().grave_act(act).map(|(of, _)| of);
            assert_eq!(of, Some(beyond), "{act}");
        }
        assert!(!teaching.rites.is_empty(), "{beyond:?}");
        for rite in &teaching.rites {
            assert!(keys.insert(&rite.key), "{} twice", rite.key);
            assert!(!rite.act.trim().is_empty() && !teaching.embraces.contains(&rite.key));
        }
    }
    let data = include_str!("../../../data/beyonds.ron");
    assert!(!data.to_lowercase().contains("mehania"));
}

#[test]
fn a_teaching_must_be_found_and_chosen() {
    let mut world = first_leg();
    let beyond = Beyond::Drake;
    let adhere = Command::Adhere { beyond };
    let refused = world.apply(adhere.clone()).unwrap_err();
    assert_eq!(refused, CommandError::NoTeaching(beyond));
    set(&mut world, beyond, FAVOURED);
    debug(&mut world, DebugCommand::FindTeaching { beyond });
    assert!(!world.favor.adheres(beyond));
    assert_eq!(world.favor.standing(beyond), FAVOURED);

    world.apply(adhere.clone()).unwrap();
    assert!(Condition::Adheres(beyond).holds_for(&world, None));
    assert_eq!(world.favor.standing(beyond), 0);
    assert_eq!(world.favor.ordinary(beyond), FAVOURED);
    assert_eq!(world.favor.gift(beyond), 0);
    let again = world.apply(adhere).unwrap_err();
    assert_eq!(again, CommandError::AlreadyAdheres(beyond));
    // No other Beyond is touched.
    let others = Beyond::ALL.into_iter().filter(|b| *b != beyond);
    assert!(others.into_iter().all(|b| !world.favor.adheres(b)));
}

/// Even someone forsaken can take one up, and stops being forsaken by it.
#[test]
fn it_goes_round_being_forsaken() {
    let mut world = first_leg();
    set(&mut world, Beyond::Ilys, FORSAKEN);
    adhering(&mut world, Beyond::Ilys);
    assert_eq!(world.favor.standing(Beyond::Ilys), 0);
    assert_eq!(world.favor.ordinary(Beyond::Ilys), FORSAKEN);
}

#[test]
fn rites_need_their_time_and_place_and_count_once() {
    let mut world = first_leg();
    let beyond = in_a_krypt(&mut world);
    nobody_near(&mut world);
    adhering(&mut world, beyond);
    let rite = Command::PerformProfaneRite { beyond };
    noon(&mut world);
    let needs = |world: &World| world.profane_rite_here(beyond).map(|rite| rite.needs);
    assert_eq!(needs(&world), Some(RiteNeeds::Krypt));
    let before = world.absolute_hour();
    let events = world.apply(rite.clone()).unwrap();
    assert_eq!(world.absolute_hour() - before, 2);
    assert!(!events
        .iter()
        .any(|event| matches!(event, Event::ProfaneRiteSeen { .. })));
    assert!(world.tales.is_empty());
    assert_eq!(world.favor.standing(beyond), 1);
    assert!(world.favor.gift(beyond) > 0);

    noon(&mut world);
    let refused = world.apply(rite.clone()).unwrap_err();
    assert_eq!(refused, CommandError::NoProfaneRite(beyond));
    midnight(&mut world);
    assert_eq!(needs(&world), Some(RiteNeeds::Dark));
    world.apply(rite.clone()).unwrap();
    assert_eq!(world.favor.standing(beyond), FAVOURED);
    midnight(&mut world);
    assert!(world.apply(rite).is_err());
    assert_eq!(world.favor.ordinary(beyond), 0);
    assert!(world.favor.standing(beyond) < CHOSEN);
}

#[test]
fn the_chance_goes_by_who_is_near_and_the_dark() {
    let mut world = first_leg();
    in_a_krypt(&mut world);
    noon(&mut world);
    crowd(&mut world, 0);
    assert_eq!(world.chance_seen(), 0);
    crowd(&mut world, 2);
    assert_eq!(world.chance_seen(), 50);
    midnight(&mut world);
    assert_eq!(world.chance_seen(), 25);
    noon(&mut world);
    crowd(&mut world, 9);
    assert_eq!(world.chance_seen(), 95);
}

#[test]
fn being_seen_hurts_the_players_name() {
    let (from, toward) = (FactionId::ECUMENCI, FactionId::PLAYER);
    let (mut seen, mut unseen) = (0, 0);
    for minute in 0..30 {
        let mut world = first_leg();
        let beyond = in_a_krypt(&mut world);
        let near = crowd(&mut world, 2);
        adhering(&mut world, beyond);
        noon(&mut world);
        world.minute = minute;
        let think = |world: &World| world.standing(near[0]).unwrap().attitude;
        let (thought, church) = (think(&world), world.base_hostility_toward(&from, &toward));
        let mut twin = world.clone();
        let rite = Command::PerformProfaneRite { beyond };
        let events = world.apply(rite.clone()).unwrap();
        assert_eq!(events, twin.apply(rite).unwrap(), "the draw is the world's");
        // Seen or not, the rite counts.
        assert_eq!(world.favor.standing(beyond), 1);
        if events.contains(&Event::ProfaneRiteSeen { by: 2 }) {
            seen += 1;
            assert_eq!(think(&world), thought.saturating_sub(10));
            let now = world.base_hostility_toward(&from, &toward);
            assert_eq!(now, church.saturating_sub(10));
            assert_eq!(world.tales.len(), 1);
            assert_eq!(
                (world.tales[0].tone, world.tales[0].size),
                (Tone::Feared, 2)
            );
        } else {
            unseen += 1;
            assert_eq!(think(&world), thought);
            assert_eq!(world.base_hostility_toward(&from, &toward), church);
            assert!(world.tales.is_empty());
        }
    }
    assert!(seen > 5 && unseen > 5, "{seen} seen, {unseen} not");
}

/// Its grave acts raise an adherent once, and offend nobody.
#[test]
fn an_embraced_act_raises_and_never_offends() {
    let mut world = first_leg();
    let beyond = Beyond::Phionyx;
    adhering(&mut world, beyond);
    let act = varif_core::favor::KILL_THE_YIELDED;
    for _ in 0..3 {
        do_grave_act(&mut world, act);
        assert_eq!(world.favor.standing(beyond), 1);
        assert_eq!(world.favor.ordinary(beyond), 0);
    }
    // Another Beyond still minds.
    do_grave_act(&mut world, "break-an-oath");
    assert_eq!(world.favor.standing(Beyond::Drake), FORSAKEN);
}

#[test]
fn renouncing_brings_the_old_standing_back() {
    let mut world = first_leg();
    let beyond = in_a_krypt(&mut world);
    nobody_near(&mut world);
    let refused = world.apply(Command::Renounce).unwrap_err();
    assert_eq!(refused, CommandError::NothingToRenounce);
    set(&mut world, beyond, FAVOURED);
    adhering(&mut world, beyond);
    noon(&mut world);
    world.apply(Command::PerformProfaneRite { beyond }).unwrap();
    let before = world.absolute_hour();
    world.apply(Command::Renounce).unwrap();
    assert_eq!(world.absolute_hour() - before, 8);
    assert!(!world.favor.adheres(beyond));
    assert_eq!(world.favor.standing(beyond), FAVOURED);
    // The teaching remembers.
    world.apply(Command::Adhere { beyond }).unwrap();
    assert_eq!(world.favor.standing(beyond), 1);
}

#[test]
fn the_page_offers_each_step() {
    let mut world = first_leg();
    let beyond = in_a_krypt(&mut world);
    crowd(&mut world, 2);
    noon(&mut world);
    let row = |world: &World| {
        let page = world.pylgrym_page();
        let rows = &page.iter().find(|s| s.title == "The Beyonds").unwrap().rows;
        let found = rows.iter().find(|row| row.name == beyond.name());
        found.unwrap().clone()
    };
    assert!(row(&world).acts.is_empty());
    assert!(!row(&world).note.contains("Apokruphal"));
    debug(&mut world, DebugCommand::FindTeaching { beyond });
    assert_eq!(row(&world).acts, [PageAct::Adhere(beyond)]);
    world
        .apply(PageAct::Adhere(beyond).command().unwrap())
        .unwrap();
    let now = row(&world);
    let both = [PageAct::Rite(beyond), PageAct::Renounce(beyond)];
    assert_eq!(now.acts, both);
    assert!(now.note.contains("50% to be seen"), "{}", now.note);
}

/// A talk can lead to a teaching, once.
#[test]
fn a_talk_can_lead_to_one() {
    let mut world = first_leg();
    let person = offer(&mut world, "hest", "FindTeaching(Khodos)");
    let found = Event::TeachingFound {
        beyond: Beyond::Khodos,
    };
    for first in [true, false] {
        world.apply(Command::Interact { person }).unwrap();
        let events = world.apply(Command::Say { line: 0 }).unwrap();
        assert_eq!(events.contains(&found), first);
        world.apply(Command::EndConversation).unwrap();
    }
    assert!(world.favor.paths.contains_key(&Beyond::Khodos));
}

/// A save from before this step has no teachings, and one with them comes
/// back whole.
#[test]
fn it_is_saved() {
    let mut world = first_leg();
    set(&mut world, Beyond::Khaska, 1);
    let old = ron::to_string(&world).unwrap();
    assert!(!old.contains("paths"));
    assert_eq!(ron::from_str::<World>(&old).unwrap().favor, world.favor);
    adhering(&mut world, Beyond::Khaska);
    let saved: World = ron::from_str(&ron::to_string(&world).unwrap()).unwrap();
    assert_eq!(saved.favor, world.favor);
    assert!(saved.favor.adheres(Beyond::Khaska));
}
