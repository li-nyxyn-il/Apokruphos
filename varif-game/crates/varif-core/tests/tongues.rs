//! Language levels (levelling, R2): Casimir's eight levels, the link between
//! Aphlian and Maphlian, the ways of studying, and what old data reads as.

use varif_core::rites::RiteLore;
use varif_core::text::event_line;
use varif_core::tongues::{hundredths_at, learn, level_of};
use varif_core::{
    load_world, Character, Command, CommandError, DebugCommand, Deed, Event, Learning, PersonId,
    SheetError, SiteId, SiteKind, Tongue, World,
};

mod common;
use common::FIRST_LEG;

fn first_leg() -> World {
    let mut world = load_world(FIRST_LEG).expect("the first leg data should load");
    common::without_encounters(&mut world);
    world
}

fn person(world: &World, key: &str) -> PersonId {
    PersonId(world.people.iter().position(|p| p.key == key).unwrap() as u32)
}

fn player(world: &World) -> &Character {
    world.player().unwrap().sheet.as_ref().unwrap()
}

fn sheet_of<'a>(world: &'a mut World, key: &str) -> &'a mut Character {
    let id = person(world, key);
    world.people[id.index()].sheet.as_mut().unwrap()
}

/// The player speaks only `tongue`.
fn speaking(world: &mut World, tongue: Tongue) {
    let sheet = sheet_of(world, "pylgrym");
    sheet.tongues = vec![tongue];
    sheet.learning.clear();
}

fn at_level(tongue: Tongue, level: u32) -> Character {
    let mut sheet = player(&first_leg()).clone();
    sheet.tongues = vec![Tongue::Shentz];
    sheet.set_tongue_level(tongue, level);
    sheet
}

/// Puts the party at `stop` at its first site of `kind`.
fn go(world: &mut World, stop: &str, kind: SiteKind) {
    let to = world.find_place(stop).unwrap();
    let sites = &world.place(to).unwrap().sites;
    let at = sites.iter().position(|site| site.kind == kind).unwrap();
    world
        .apply(Command::Debug(DebugCommand::Teleport {
            place: to,
            site: Some(SiteId(at as u32)),
        }))
        .unwrap();
}

/// Out of the starting town and into a pitched camp with Donold, whose
/// tongue is Aphlian.
fn camp_with_donold(world: &mut World) {
    let to = world.find_place("falls").unwrap();
    let time = varif_core::GameMinutes::from_hours(1);
    world.apply(Command::Travel { to, time }).unwrap();
    world.apply(Command::MakeCamp).unwrap();
}

/// The Design Bible: learning 10 of the hundred brings level 1 and 5 more,
/// 25 brings level 2 and 30, and so on; 95 brings level 6 and the whole.
#[test]
fn each_level_comes_five_hundredths_early_and_gives_them() {
    for (level, reached, given) in [
        (1, 10, 15),
        (2, 25, 30),
        (3, 40, 45),
        (4, 55, 60),
        (5, 70, 75),
        (6, 95, 100),
    ] {
        assert_eq!(learn(reached - 2, 1), reached - 1, "not yet {level}");
        assert_eq!(level_of(reached - 1), level - 1);
        assert_eq!(learn(reached - 1, 1), given, "{level}");
        assert_eq!(level_of(given), level);
        assert_eq!(hundredths_at(level), given);
    }
    assert_eq!(level_of(0), 0);
    assert_eq!(learn(100, 5), 100, "study goes no further than level 6");
    // A large lesson passes through every level on the way.
    assert_eq!(learn(0, 25), 30);
}

#[test]
fn a_listed_tongue_is_held_at_6_and_an_old_sheet_reads_the_same() {
    let world = first_leg();
    let sheet = player(&world);
    assert_eq!(sheet.tongues, [Tongue::Shentz, Tongue::Maphlian]);
    assert_eq!(sheet.tongue_level(Tongue::Shentz), 6);
    assert_eq!(sheet.tongue_level(Tongue::Koloudian), 0);
    let text = ron::to_string(sheet).unwrap();
    assert!(!text.contains("learning") && !text.contains("studied_on"));
    assert_eq!(&ron::from_str::<Character>(&text).unwrap(), sheet);

    let some = at_level(Tongue::Koloudian, 4);
    let text = ron::to_string(&some).unwrap();
    assert_eq!(ron::from_str::<Character>(&text).unwrap(), some);
    assert_eq!(some.partial_tongue_list(), "Koloudian (Grasping)");
}

#[test]
fn aphlian_and_maphlian_give_half_of_each_other_up_to_3() {
    let pair = [Tongue::Aphlian, Tongue::Maphlian];
    for (studied, other) in [pair, [pair[1], pair[0]]].map(|[a, b]| (a, b)) {
        for (level, held) in [(0, 0), (1, 0), (2, 1), (3, 1), (4, 2), (5, 2), (6, 3)] {
            let sheet = at_level(studied, level);
            assert_eq!(sheet.tongue_level(studied), level);
            assert_eq!(sheet.tongue_level(other), held, "{studied:?} at {level}");
        }
        // Both studied: the higher counts, and neither raises the other.
        let mut both = at_level(studied, 6);
        both.set_tongue_level(other, 2);
        assert_eq!(both.tongue_level(other), 3);
        assert_eq!(both.tongue_level(studied), 6);
    }
    assert_eq!(
        at_level(Tongue::Yhlgori, 6).tongue_level(Tongue::OldShentz),
        0
    );
}

#[test]
fn an_evening_in_camp_teaches_two_hundredths_once_a_day() {
    let mut world = first_leg();
    speaking(&mut world, Tongue::Koloudian);
    let study = Command::Study {
        tongue: Tongue::Aphlian,
    };
    assert_eq!(
        world.apply(study.clone()),
        Err(CommandError::NobodyTeaches(Tongue::Aphlian)),
        "no camp"
    );
    camp_with_donold(&mut world);
    assert_eq!(
        world.lessons().iter().map(|l| l.tongue).collect::<Vec<_>>(),
        [Tongue::Aphlian]
    );
    let before = (world.date, world.hour);
    let events = world.apply(study.clone()).unwrap();
    let lines: Vec<String> = events.iter().map(|e| event_line(&world, e)).collect();
    assert!(
        lines[0].contains("studies Aphlian with Donold"),
        "{lines:?}"
    );
    assert!(lines[1].contains("Aphlian, 2 in 100"), "{lines:?}");
    assert_eq!(player(&world).tongue_learned(Tongue::Aphlian), 2);
    assert_eq!(before.0, world.date, "the same day");
    assert_eq!(world.hour, before.1 + 2);
    assert!(world.lessons().is_empty());
    assert_eq!(
        world.apply(study.clone()),
        Err(CommandError::AlreadyStudied)
    );

    while world.date == before.0 {
        world.apply(Command::Rest).unwrap();
    }
    sheet_of(&mut world, "pylgrym").fatigue = 49;
    assert_eq!(
        world.apply(study.clone()),
        Err(CommandError::TooTiredToStudy)
    );
    sheet_of(&mut world, "pylgrym").fatigue = 50;
    world.apply(study).unwrap();
    assert_eq!(player(&world).tongue_learned(Tongue::Aphlian), 4);
}

#[test]
fn a_companion_below_6_teaches_nothing() {
    let mut world = first_leg();
    speaking(&mut world, Tongue::Koloudian);
    camp_with_donold(&mut world);
    let donold = sheet_of(&mut world, "donold");
    donold.set_tongue_level(Tongue::Vinhili, 5);
    let taught: Vec<Tongue> = world.lessons().iter().map(|l| l.tongue).collect();
    assert_eq!(taught, [Tongue::Aphlian]);
}

#[test]
fn a_day_at_a_nedia_teaches_five_and_only_what_it_has() {
    let mut world = first_leg();
    speaking(&mut world, Tongue::Koloudian);
    let yhlgori = Command::Study {
        tongue: Tongue::Yhlgori,
    };
    go(&mut world, "yhlgrym", SiteKind::Gate);
    assert!(world.apply(yhlgori.clone()).is_err(), "not at the gate");
    go(&mut world, "yhlgrym", SiteKind::Nedia);
    assert_eq!(
        world.apply(Command::Study {
            tongue: Tongue::Kamloran
        }),
        Err(CommandError::NobodyTeaches(Tongue::Kamloran))
    );
    world.apply(yhlgori.clone()).unwrap();
    assert_eq!(player(&world).tongue_learned(Tongue::Yhlgori), 5);

    // A ruined nedia teaches nobody.
    let mut ruined = first_leg();
    speaking(&mut ruined, Tongue::Koloudian);
    go(&mut ruined, "yhlgrym", SiteKind::Nedia);
    let at = ruined.party_at.index();
    ruined.places[at].temple.as_mut().unwrap().ruined = true;
    assert!(ruined.apply(yhlgori).is_err());
}

#[test]
fn only_the_first_talk_of_the_day_teaches() {
    let mut world = first_leg();
    speaking(&mut world, Tongue::Koloudian);
    let donold = person(&world, "donold");
    let talk = |world: &mut World| {
        let events = world.apply(Command::Interact { person: donold }).unwrap();
        world.apply(Command::EndConversation).unwrap();
        events
            .iter()
            .filter(|e| matches!(e, Event::TongueLearned { .. }))
            .count()
    };
    assert_eq!(talk(&mut world), 1);
    for _ in 0..9 {
        assert_eq!(talk(&mut world), 0);
    }
    assert_eq!(player(&world).tongue_learned(Tongue::Aphlian), 1);
    let today = world.date;
    world
        .apply(Command::Debug(DebugCommand::AdvanceMinutes {
            minutes: 24 * 60,
        }))
        .unwrap();
    assert!(world.date > today);
    assert_eq!(talk(&mut world), 1);
    assert_eq!(player(&world).tongue_learned(Tongue::Aphlian), 2);
}

/// The sample Pylgrym's Maphlian gives Aphlian at 3, so study goes on from
/// 45 hundredths. The level was held already, so only level 6 is a deed.
#[test]
fn studying_a_linked_tongue_starts_from_what_is_held_and_never_passes_3_alone() {
    let mut world = first_leg();
    let donold = person(&world, "donold");
    world.apply(Command::Interact { person: donold }).unwrap();
    world.apply(Command::EndConversation).unwrap();
    assert_eq!(player(&world).tongue_learned(Tongue::Aphlian), 46);
    assert!(player(&world).deeds.is_empty());

    // However long Maphlian is studied, Aphlian stays at 3.
    let mut sheet = at_level(Tongue::Maphlian, 0);
    for learned in 1..=100 {
        sheet.learning.clear();
        sheet.tongues = vec![Tongue::Shentz];
        if learned < 100 {
            sheet.learning.push(Learning {
                tongue: Tongue::Maphlian,
                learned,
                heard_on: None,
            });
        } else {
            sheet.tongues.push(Tongue::Maphlian);
        }
        assert!(sheet.tongue_level(Tongue::Aphlian) <= 3);
    }
}

#[test]
fn levels_3_and_6_are_deeds_of_the_one_who_studied() {
    let mut world = first_leg();
    speaking(&mut world, Tongue::Koloudian);
    let donold = person(&world, "donold");
    for (learned, level) in [(39, 3), (94, 6)] {
        let today = world.date;
        let sheet = sheet_of(&mut world, "pylgrym");
        sheet.learning = vec![Learning {
            tongue: Tongue::Aphlian,
            learned,
            heard_on: None,
        }];
        world.apply(Command::Interact { person: donold }).unwrap();
        world.apply(Command::EndConversation).unwrap();
        let done = player(&world).deeds.last().unwrap();
        assert_eq!(
            done.deed,
            Deed::Tongue {
                tongue: Tongue::Aphlian,
                level
            }
        );
        assert_eq!((done.worth, done.on), (1, today));
    }
    assert_eq!(player(&world).deeds.len(), 2);
    assert_eq!(
        player(&world).tongues,
        [Tongue::Koloudian, Tongue::Aphlian],
        "learned in full, it is one of their tongues"
    );
    assert!(player(&world).learning.is_empty());
    assert!(sheet_of(&mut world, "donold").deeds.is_empty());
}

/// Three points a level, and the full twenty at 6.
#[test]
fn yhlgori_in_a_rite_counts_by_its_level() {
    for (level, chance) in [
        (0, 40),
        (1, 43),
        (2, 46),
        (3, 49),
        (4, 52),
        (5, 55),
        (6, 60),
    ] {
        let mut sheet = at_level(Tongue::Yhlgori, level);
        sheet.litany = true;
        let odds = RiteLore::from_sheet(&sheet).odds(0, None).unwrap();
        assert_eq!(odds.chance, chance, "level {level}");
    }
    // A fight saved before levels existed said only yes or no.
    for (old, level) in [("true", 6), ("false", 0), ("4", 4)] {
        let text = format!("(litany:true,names:[],yhlgori:{old},kraiark:false)");
        assert_eq!(ron::from_str::<RiteLore>(&text).unwrap().yhlgori, level);
    }
}

#[test]
fn the_debug_menu_sets_a_tongue_and_refuses_level_8() {
    let mut world = first_leg();
    let id = world.player_id().unwrap();
    let mut set = |tongue, level| {
        let person = id;
        world.apply(Command::Debug(DebugCommand::SetTongue {
            person,
            tongue,
            level,
        }))
    };
    set(Tongue::Yhlgori, 7).unwrap();
    assert!(set(Tongue::Yhlgori, 8).is_err());
    set(Tongue::Yhlgori, 4).unwrap();
    set(Tongue::Shentz, 0).unwrap();
    assert!(set(Tongue::Maphlian, 5).is_err(), "the last fluent tongue");
    assert_eq!(player(&world).tongue_level(Tongue::Yhlgori), 4);
    player(&world).check().unwrap();
}

#[test]
fn a_sheet_with_a_bad_tongue_in_progress_is_refused() {
    let mut sheet = at_level(Tongue::Koloudian, 2);
    sheet.check().unwrap();
    sheet.learning[0].learned = 100;
    let error = SheetError::LearnedOutOfRange(Tongue::Koloudian, 100);
    assert_eq!(sheet.check(), Err(error));
    sheet.learning[0].learned = 30;
    sheet.tongues.push(Tongue::Koloudian);
    let error = SheetError::DuplicateTongue(Tongue::Koloudian);
    assert_eq!(sheet.check(), Err(error));
    sheet.learning.clear();
    sheet.scholar = vec![Tongue::Koloudian];
    sheet.check().unwrap();
    sheet.scholar = vec![Tongue::Kamloran];
    let error = SheetError::ScholarNotFluent(Tongue::Kamloran);
    assert_eq!(sheet.check(), Err(error));
}
