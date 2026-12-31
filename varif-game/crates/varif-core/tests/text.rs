//! The shared event wording. A scripted session through the first leg is
//! pinned line by line, so a change of words shows up in review.

mod common;
use common::FIRST_LEG;
use varif_core::combat::{ActorKey, CombatEvent, Contact, Struck};
use varif_core::text::{camp_note, combat_line, event_line};
use varif_core::{load_world, Command, GameMinutes, TimeMode, World};
use varif_core::{Night, Portion};

fn first_leg() -> World {
    load_world(FIRST_LEG).expect("the first leg data should load")
}

/// Applies each command and returns the lines a front end would show.
fn session(world: &mut World, commands: Vec<Command>) -> Vec<String> {
    let mut lines = Vec::new();
    for command in commands {
        let name = format!("{command:?}");
        let events = world
            .apply(command)
            .unwrap_or_else(|e| panic!("{name} was refused: {e:?}"));
        for event in events.iter().filter(|e| !e.unseen()) {
            lines.push(event_line(world, event));
        }
    }
    lines
}

#[test]
fn a_session_on_the_first_leg_reads_as_pinned() {
    let mut world = first_leg();
    let falls = world.find_place("falls").unwrap();
    let lines = session(
        &mut world,
        vec![
            Command::SetTimeScale { scale: 10 },
            Command::SetTimeMode {
                mode: TimeMode::RealTime,
            },
            Command::SetTimeMode {
                mode: TimeMode::TurnBased,
            },
            Command::Wait { hours: 2 },
            Command::WriteJournal {
                text: "Setting out for the falls.".to_string(),
            },
            Command::Travel {
                to: falls,
                time: GameMinutes::from_hours(1),
            },
            Command::MakeCamp,
            Command::Rest,
            Command::PackUp,
        ],
    );
    let expected = [
        "The clock runs at 10× real time.",
        "The clock is now real time.",
        "The clock is now turn-based.",
        "The party waits 2 hours.",
        "The entry is written.",
        "The party leaves Sthepenhall for Hylvynhani Falls.",
        "  Something meets the party on the road.",
        "  2 Jackalope on the road, keeping their distance.",
        "The party travels 1 league in 1 hour. It stops with 44 leagues left to Hylvynhani Falls. Fatigue: The Pylgrym 100, Donold Audsen 100.",
        "The party makes camp beside the road. An hour passes.",
        "The party sleeps eight hours in camp beside the road. Uses 2 food, 2 water, 1 wood. Fatigue: The Pylgrym 100, Donold Audsen 100.",
        "The night's rest restores resilience: The Pylgrym 105.",
        "The Pylgrym's Food, consumed, restores 10 health.",
        "The party packs up the camp beside the road. An hour passes.",
    ];
    assert_eq!(lines, expected);
}

#[test]
fn a_fight_beat_names_the_fighters_it_is_given() {
    let (ana, wolf) = (ActorKey::person("ana"), ActorKey::mob(1));
    let name = |key: ActorKey| if key == ana { "Ana" } else { "the wolf" }.to_string();
    for (contact, line) in [
        (Contact::Clean, "Ana hits the wolf for 4."),
        (Contact::Glancing, "Ana's blow glances off the wolf for 4."),
        (Contact::Guarded, "the wolf blocks Ana's blow and takes 4."),
    ] {
        let hit = CombatEvent::AttackResolved {
            attacker: ana,
            target: wolf,
            hit: true,
            damage: 4,
            struck: Struck::Health,
            contact,
        };
        assert_eq!(combat_line(&hit, &name).as_deref(), Some(line));
    }
    let down = CombatEvent::Downed { actor: wolf };
    assert_eq!(
        combat_line(&down, &name).as_deref(),
        Some("the wolf is down.")
    );
    let step = CombatEvent::SubStepBegan { n: 1 };
    assert_eq!(combat_line(&step, &name), None, "timing has no words");
}

/// A camp off the road is named by its place, and the camp note names each
/// penalty from the rules.
#[test]
fn camp_lines_name_the_place_and_each_penalty() {
    let world = first_leg();
    let falls = world.find_place("falls").unwrap();
    let packed = varif_core::Event::PackedUp {
        at: falls,
        on: world.date,
        on_road: false,
    };
    assert_eq!(
        event_line(&world, &packed),
        "The party packs up the camp at Hylvynhani Falls. An hour passes."
    );
    // The camp note names each penalty from the rules.
    let all = Portion { had: 4, need: 4 };
    let some = Portion { had: 2, need: 4 };
    let none = Portion { had: 0, need: 4 };
    let one = Portion { had: 1, need: 1 };
    let night = Night {
        food: all,
        water: all,
        wood: one,
        shelter: all,
    };
    assert_eq!(camp_note(&night), " Uses 4 food, 4 water, 1 wood.");
    let night = Night {
        food: some,
        water: none,
        wood: Portion { had: 0, need: 1 },
        shelter: some,
    };
    assert_eq!(
        camp_note(&night),
        " Uses 2 food. Food for 2 of 4: 3 fatigue. No water: 5 health. \
         No wood for a fire: 5 resilience. Tents for 2 of 4: a poor night's rest."
    );
}

/// An encounter forced in a town has the town at both ends.
#[test]
fn an_encounter_in_a_town_names_the_town() {
    let world = first_leg();
    let at = world.party_at;
    let met = varif_core::Event::RoadEncounter {
        from: at,
        to: at,
        on: world.date,
    };
    assert_eq!(
        event_line(&world, &met),
        "  Something meets the party in Sthepenhall."
    );
}
