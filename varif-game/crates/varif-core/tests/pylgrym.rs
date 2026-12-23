//! The Pylgrym's own page (levelling, R8): what a new one sees, and that it
//! follows the world.

use varif_core::{
    load_world, Beyond, Command, DebugCommand, PageAct, PageRow, PageSection, Skill, Tone, Tongue,
    World, FORSAKEN,
};

mod common;
use common::FIRST_LEG;

fn first_leg() -> World {
    let mut world = load_world(FIRST_LEG).expect("the first leg data should load");
    common::without_encounters(&mut world);
    world
}

fn sheet(world: &mut World) -> &mut varif_core::Character {
    let id = world.player_id().unwrap();
    world.people[id.index()].sheet.as_mut().unwrap()
}

fn section(world: &World, title: &str) -> PageSection {
    let page = world.pylgrym_page();
    let found = page.into_iter().find(|section| section.title == title);
    found.unwrap_or_else(|| panic!("no section {title}"))
}

fn row(world: &World, title: &str, name: &str) -> PageRow {
    let rows = section(world, title).rows;
    let found = rows.into_iter().find(|row| row.name == name);
    found.unwrap_or_else(|| panic!("no {name} in {title}"))
}

/// A new Pylgrym sees every section, with something to read in each.
#[test]
fn a_new_pylgrym_sees_sensible_empty_sections() {
    let mut world = first_leg();
    let blank = sheet(&mut world);
    blank.tongues.clear();
    blank.learning.clear();
    let page = world.pylgrym_page();
    let titles: Vec<&str> = page.iter().map(|section| section.title).collect();
    assert_eq!(
        titles,
        [
            "Level and skills",
            "Tales",
            "The Beyonds",
            "Tongues",
            "Texts"
        ]
    );
    let about = |title| section(&world, title).about.join(" ");
    assert_eq!(
        about("Level and skills"),
        "Level 1 3 more deeds to reach level 2. No points to spend. Each level brings one."
    );
    let tales = about("Tales");
    assert!(tales.starts_with("In all: A stranger. In "), "{tales}");
    assert!(tales.ends_with("Nobody tells any tale of you yet."));
    assert_eq!(about("Tongues"), "You have learned no tongue yet.");
    assert_eq!(about("Texts"), "You have found no text yet.");
    assert_eq!(page[0].rows.len(), Skill::ALL.len());
    assert!(page[0].rows.iter().all(|row| row.acts.is_empty()));
    assert!(page[1].rows.is_empty() && page[3].rows.is_empty());
    assert_eq!(page[2].rows.len(), 9);
    assert!(page[2].rows.iter().all(|row| row.value == "Unmarked"));
}

#[test]
fn points_deeds_and_gates_show() {
    let mut world = first_leg();
    sheet(&mut world).level = 5;
    let brawl = |world: &World| row(world, "Level and skills", "Brawl");
    assert_eq!(brawl(&world).acts, [PageAct::Raise(Skill::Brawl)]);
    for _ in 0..3 {
        let skill = Skill::Brawl;
        world.apply(Command::RaiseSkill { skill }).unwrap();
    }
    let now = brawl(&world);
    assert_eq!((now.value.as_str(), now.acts.len()), ("3 of 5", 0));
    assert!(now.note.ends_with("Rank 4 opens at level 10."), "{now:?}");
    let about = section(&world, "Level and skills").about;
    assert_eq!(about[2], "1 point to spend.");
    sheet(&mut world).level = varif_core::MAX_LEVEL;
    let about = section(&world, "Level and skills").about;
    assert_eq!(about[1], "There is no higher level.");
}

/// A tale names the towns it has got to, and more of them as days pass.
#[test]
fn tales_say_where_they_are_told() {
    let mut world = first_leg();
    let tell = DebugCommand::StartTale {
        tone: Tone::Honoured,
        size: 2,
    };
    world.apply(Command::Debug(tell)).unwrap();
    let here = world.place_name(world.party_at).to_string();
    let first = section(&world, "Tales");
    assert_eq!(first.rows[0].value, "honoured");
    assert!(first.rows[0].note.contains(&format!("Told in {here}")));
    let heard = |world: &World| world.tale_heard_in(&world.tales[0]).len();
    let before = heard(&world);
    assert_eq!(world.tale_heard_in(&world.tales[0])[0], world.party_at);
    world.date = world.date.plus_days(30);
    assert!(heard(&world) > before);
}

#[test]
fn standings_and_tongues_show() {
    let mut world = first_leg();
    for (beyond, standing) in [(Beyond::Drake, 1), (Beyond::Ilys, FORSAKEN)] {
        let set = DebugCommand::SetFavor { beyond, standing };
        world.apply(Command::Debug(set)).unwrap();
    }
    let drake = row(&world, "The Beyonds", "Drake");
    assert_eq!(drake.value, "Noticed");
    assert!(drake.note.ends_with("tires you 10% less."), "{drake:?}");
    let ilys = row(&world, "The Beyonds", "Ilys");
    assert_eq!(ilys.value, "Forsaken");
    assert!(ilys.note.ends_with("One penance is owed at their krypt."));

    let me = sheet(&mut world);
    me.tongues.clear();
    me.learning.clear();
    me.set_tongue_level(Tongue::Aphlian, 6);
    me.set_tongue_level(Tongue::Shentz, 2);
    let tongue = |name| row(&world, "Tongues", name);
    assert_eq!(tongue("Aphlian").value, "Proficient (6)");
    assert_eq!(
        tongue("Aphlian").note,
        "To be a Scholar takes two of these: a teacher, an old text and a task."
    );
    assert_eq!(tongue("Maphlian").value, "Broken (3)");
    assert_eq!(tongue("Maphlian").note, "From knowing Aphlian.");
    assert_eq!(tongue("Shentz").value, "Quaint (2)");
    assert!(tongue("Shentz")
        .note
        .ends_with("hundredths short of Broken."));
    assert_eq!(section(&world, "Tongues").rows.len(), 3);
}
