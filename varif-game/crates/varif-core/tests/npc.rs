//! NPC behaviour: who is nearby, how friendly they are, and what can be said.

use varif_core::{
    default_tree, friendliness, load_world, time_on_foot, Band, Bucket, Command, CommandError,
    DataError, DialogueLine, Event, FactionId, GameMinutes, PersonId, Standing, World,
};

mod common;
use common::FIRST_LEG;

fn first_leg() -> World {
    load_world(FIRST_LEG).expect("the first leg data should load")
}

fn person(world: &World, key: &str) -> PersonId {
    let index = world
        .people
        .iter()
        .position(|p| p.key == key)
        .expect("the person should exist");
    PersonId(index as u32)
}

fn walk(world: &mut World, stop: &str) {
    let to = world.find_place(stop).unwrap();
    while world.party_at != to || world.journey.is_some() {
        let left = world
            .journey
            .map(|journey| journey.left())
            .unwrap_or_else(|| world.road_between(world.party_at, to).unwrap().length);
        world
            .apply(Command::Travel {
                to,
                time: time_on_foot(left).min(GameMinutes::from_hours(8)),
            })
            .unwrap();
    }
}

/// The sample residents of Yhlgrym live there; the party starts in Sthepenhall.
fn at_yhlgrym(world: &mut World) {
    walk(world, "falls");
    walk(world, "yhlgrym");
}

/// Walks inside the current place to the site `key` stands at.
fn stand_with(world: &mut World, key: &str) {
    let site = world
        .person(person(world, key))
        .unwrap()
        .site
        .expect("they should be at a site");
    if world.party_site != Some(site) {
        world.apply(Command::Walk { to: site }).unwrap();
    }
}

fn texts(world: &World, id: PersonId) -> Vec<String> {
    world
        .dialogue_options(id)
        .iter()
        .map(|l| l.text.clone())
        .collect()
}

#[test]
fn friendliness_is_the_floor_of_the_root_of_attitude_times_hostility() {
    assert_eq!(friendliness(75, 50), 61);
    assert_eq!(friendliness(100, 0), 0);
    assert_eq!(friendliness(0, 100), 0);
    assert_eq!(friendliness(100, 100), 100);
    assert_eq!(friendliness(50, 2), 10);
    assert_eq!(friendliness(50, 1), 7);
}

#[test]
fn scores_fall_into_low_average_and_high() {
    for (score, band) in [
        (0, Band::Low),
        (30, Band::Low),
        (31, Band::Average),
        (70, Band::Average),
        (71, Band::High),
        (100, Band::High),
    ] {
        assert_eq!(Band::of(score), band, "score {score}");
    }
}

#[test]
fn each_score_opens_one_bucket_and_a_follower_one_more() {
    // Hostility 20 and attitude 90 give friendliness 42.
    let standing = Standing::new(90, 20, false);
    assert_eq!(standing.friendliness, 42);
    assert_eq!(
        standing.buckets(),
        [
            Bucket::Friendliness(Band::Average),
            Bucket::Hostility(Band::Low),
            Bucket::Attitude(Band::High),
        ]
    );

    let follower = Standing::new(90, 20, true);
    assert_eq!(follower.buckets().last(), Some(&Bucket::Follower));
    assert_eq!(follower.buckets().len(), 4);
}

#[test]
fn the_npcs_where_the_player_is_are_nearby() {
    let mut world = first_leg();
    let donold = person(&world, "donold");
    let hest = person(&world, "hest");
    let jhonnohj = person(&world, "jhonnohj");
    let syla = person(&world, "syla");
    let mael = person(&world, "mael");

    // The party starts at Sthepenhall's gate. Only the follower is with them.
    assert_eq!(world.nearby_npcs(), [donold]);

    // In Yhlgrym the warden is at the North Gate. The Kraiark is at the krypt,
    // the merchant at the market, the steward at the palace.
    at_yhlgrym(&mut world);
    assert_eq!(world.nearby_npcs(), [donold, hest]);

    stand_with(&mut world, "jhonnohj");
    assert_eq!(world.nearby_npcs(), [donold, jhonnohj]);

    // The walk ends at 20:00. Catch the start of Bren's next market shift
    // at 16:00, when he joins the merchant rather than his stored post.
    assert_eq!(world.hour, 20);
    world.apply(Command::Wait { hours: 20 }).unwrap();
    stand_with(&mut world, "syla");
    let bren = person(&world, "bren");
    let market = world.current_site(syla).unwrap();
    assert_eq!(world.current_site(bren), Some(market));
    // Iorvyn has wandered within talking distance from the nearby inn.
    let iorvyn = person(&world, "iorvyn");
    assert_eq!(world.nearby_npcs(), [donold, syla, bren, iorvyn]);

    // Bren has sauntered over from the market to the palace beside it.
    stand_with(&mut world, "mael");
    assert_eq!(world.nearby_npcs(), [donold, mael, bren]);
    let palace = world.party_cell().unwrap();
    let (x, y) = world.npc_cell(bren).unwrap();
    assert!(x.abs_diff(palace.0).max(y.abs_diff(palace.1)) <= 2);

    // A follower walks with the player. A place with no sites has everyone there.
    walk(&mut world, "falls");
    assert_eq!(world.nearby_npcs(), [donold]);
}

#[test]
fn standing_comes_from_attitude_and_faction_hostility() {
    let world = first_leg();
    // Jhonnohj: attitude 50, Ecumenci hostility toward the player 50.
    let jhonnohj = world.standing(person(&world, "jhonnohj")).unwrap();
    assert_eq!((jhonnohj.attitude, jhonnohj.hostility), (50, 50));
    assert_eq!(jhonnohj.friendliness, 50);
    assert!(!jhonnohj.follower);

    // Donold: attitude 50, Audsen hostility toward the player 70.
    let donold = world.standing(person(&world, "donold")).unwrap();
    assert_eq!(donold.friendliness, 59);
    assert!(donold.follower);

    // The player has no standing toward themself.
    let player = PersonId(world.people.iter().position(|p| p.is_player()).unwrap() as u32);
    assert_eq!(world.standing(player), None);
}

#[test]
fn interacting_opens_a_conversation_with_the_lines_on_offer() {
    let mut world = first_leg();
    at_yhlgrym(&mut world);
    let jhonnohj = person(&world, "jhonnohj");
    // Someone at another site cannot be talked to.
    let before = world.clone();
    assert_eq!(
        world.apply(Command::Interact { person: jhonnohj }),
        Err(CommandError::NotHere)
    );
    assert_eq!(world, before);
    stand_with(&mut world, "jhonnohj");

    let events = world.apply(Command::Interact { person: jhonnohj }).unwrap();
    assert!(matches!(
        events[..],
        // He speaks Yhlgori, and the first talk of a day teaches a little.
        [Event::ConversationOpened { person, standing, .. }, Event::TongueLearned { .. }]
            if person == jhonnohj && standing.friendliness == 50
    ));
    assert_eq!(world.conversation, Some(jhonnohj));

    // Average friendliness, hostility and attitude, then his own line, and
    // asking him along.
    assert_eq!(
        texts(&world, jhonnohj),
        [
            "Good day to you.",
            "What news from your people?",
            "Do you know the road ahead?",
            "What does a Kraiark do in Yhlgrym?",
            "Travel with me.",
        ]
    );

    let events = world.apply(Command::Say { line: 3 }).unwrap();
    assert_eq!(
        events,
        [Event::Said {
            person: jhonnohj,
            text: "What does a Kraiark do in Yhlgrym?".to_string(),
            reply: "Keeps the Krypt, and keeps an eye on pylgryms like you.".to_string(),
        }]
    );

    // While talking, nothing else can be done.
    let before = world.clone();
    let falls = world.find_place("falls").unwrap();
    assert_eq!(
        world.apply(Command::Travel {
            to: falls,
            time: GameMinutes::from_hours(8),
        }),
        Err(CommandError::InConversation)
    );
    assert_eq!(
        world.apply(Command::Interact { person: jhonnohj }),
        Err(CommandError::InConversation)
    );
    assert_eq!(
        world.apply(Command::Say { line: 99 }),
        Err(CommandError::UnknownLine(99))
    );
    assert_eq!(world, before, "a refused command must change nothing");

    // The general farewell of the data, as he has none of his own.
    assert_eq!(parting(&mut world, jhonnohj), "Farewell, pylgrym.");
    world
        .apply(Command::Travel {
            to: falls,
            time: GameMinutes::from_hours(8),
        })
        .unwrap();
}

fn farewell(reply: &str) -> DialogueLine {
    DialogueLine {
        bucket: Bucket::Farewell,
        text: "Farewell.".to_string(),
        reply: reply.to_string(),
    }
}

/// The party talking to Jhonnohj, who has flat lines only, with these
/// farewells of the world's and of his own.
fn talking_to_jhonnohj(general: &[&str], own: &[&str]) -> (World, PersonId) {
    let mut world = first_leg();
    let jhonnohj = person(&world, "jhonnohj");
    world.dialogue.retain(|l| l.bucket != Bucket::Farewell);
    world.dialogue.extend(general.iter().map(|r| farewell(r)));
    let his = &mut world.people[jhonnohj.index()].dialogue;
    his.extend(own.iter().map(|r| farewell(r)));
    at_yhlgrym(&mut world);
    stand_with(&mut world, "jhonnohj");
    world.apply(Command::Interact { person: jhonnohj }).unwrap();
    (world, jhonnohj)
}

/// What Jhonnohj says as the player leaves.
fn parting(world: &mut World, jhonnohj: PersonId) -> String {
    let events = world.apply(Command::EndConversation).unwrap();
    assert_eq!(world.conversation, None);
    match &events[..] {
        [Event::Said {
            person,
            text,
            reply,
        }, Event::ConversationEnded { person: left }] => {
            assert_eq!((*person, *left), (jhonnohj, jhonnohj));
            assert_eq!(text, "Farewell.");
            reply.clone()
        }
        other => panic!("no farewell in {other:?}"),
    }
}

#[test]
fn leaving_draws_a_farewell_which_is_never_offered_as_a_line() {
    let (mut world, jhonnohj) = talking_to_jhonnohj(&["Go well."], &[]);
    assert!(!texts(&world, jhonnohj).contains(&"Farewell.".to_string()));
    assert_eq!(parting(&mut world, jhonnohj), "Go well.");
}

#[test]
fn a_farewell_of_their_own_comes_before_the_general_ones() {
    let (mut world, jhonnohj) = talking_to_jhonnohj(&["Go well."], &["The Krypt keeps you."]);
    assert_eq!(parting(&mut world, jhonnohj), "The Krypt keeps you.");
}

#[test]
fn several_farewells_take_turns_by_the_day() {
    let (mut world, jhonnohj) = talking_to_jhonnohj(&[], &["One.", "Two."]);
    let today = parting(&mut world, jhonnohj);
    world.apply(Command::Interact { person: jhonnohj }).unwrap();
    assert_eq!(parting(&mut world, jhonnohj), today, "the same all day");
    world.date = world.date.plus_days(1);
    world.apply(Command::Interact { person: jhonnohj }).unwrap();
    assert_ne!(parting(&mut world, jhonnohj), today);
}

#[test]
fn someone_with_no_farewell_just_ends_the_talk() {
    // A farewell with no words from them is no farewell.
    let (mut world, jhonnohj) = talking_to_jhonnohj(&[], &[" "]);
    assert_eq!(
        world.apply(Command::EndConversation).unwrap(),
        [Event::ConversationEnded { person: jhonnohj }]
    );
}

#[test]
fn someone_with_a_tree_of_their_own_says_no_farewell() {
    let (mut world, jhonnohj) = talking_to_jhonnohj(&["Go well."], &["The Krypt keeps you."]);
    world.people[jhonnohj.index()].tree = Some(default_tree(&world.dialogue));
    assert_eq!(
        world.apply(Command::EndConversation).unwrap(),
        [Event::ConversationEnded { person: jhonnohj }]
    );
}

#[test]
fn a_change_of_attitude_changes_what_can_be_said() {
    let mut world = first_leg();
    let jhonnohj = person(&world, "jhonnohj");
    // Only a follower is offered follower lines.
    let follower_line = "How are you holding up?".to_string();
    assert!(texts(&world, person(&world, "donold")).contains(&follower_line));
    assert!(!texts(&world, jhonnohj).contains(&follower_line));

    world
        .apply(Command::SetAttitude {
            person: jhonnohj,
            index: 90,
        })
        .unwrap();
    // Attitude 90 and hostility 50: friendliness 67, still average.
    let lines = texts(&world, jhonnohj);
    assert!(lines.contains(&"Will you tell me about yourself?".to_string()));
    assert!(!lines.contains(&"Do you know the road ahead?".to_string()));
    assert!(lines.contains(&"Good day to you.".to_string()));
}

#[test]
fn friendliness_of_exactly_ten_is_enough_to_talk() {
    let mut world = first_leg();
    at_yhlgrym(&mut world);
    let jhonnohj = person(&world, "jhonnohj");
    stand_with(&mut world, "jhonnohj");
    world
        .apply(Command::SetHostility {
            from: FactionId::ECUMENCI,
            toward: FactionId::PLAYER,
            index: 2,
        })
        .unwrap();
    world.apply(Command::Interact { person: jhonnohj }).unwrap();
    assert_eq!(world.conversation, Some(jhonnohj));
    // Low friendliness and a low hostility index, average attitude. He would
    // not come along with someone he likes this little.
    assert_eq!(
        texts(&world, jhonnohj),
        [
            "I mean you no harm.",
            "Your people and mine need not quarrel.",
            "Do you know the road ahead?",
            "What does a Kraiark do in Yhlgrym?",
        ]
    );
}

#[test]
fn a_bad_interaction_is_refused() {
    let mut world = first_leg();
    let jhonnohj = person(&world, "jhonnohj");
    let player = PersonId(world.people.iter().position(|p| p.is_player()).unwrap() as u32);
    walk(&mut world, "falls");
    let before = world.clone();

    assert_eq!(
        world.apply(Command::Interact { person: jhonnohj }),
        Err(CommandError::NotHere)
    );
    assert_eq!(
        world.apply(Command::Interact { person: player }),
        Err(CommandError::NotAnNpc)
    );
    assert_eq!(
        world.apply(Command::Interact {
            person: PersonId(99)
        }),
        Err(CommandError::UnknownPerson(PersonId(99)))
    );
    assert_eq!(
        world.apply(Command::Say { line: 0 }),
        Err(CommandError::NotInConversation)
    );
    assert_eq!(
        world.apply(Command::EndConversation),
        Err(CommandError::NotInConversation)
    );
    assert_eq!(world, before);
}

#[test]
fn a_bad_data_file_for_people_or_dialogue_is_refused() {
    let city = |people: &str| {
        format!(
            r#"(
        start: (year: 192, month: 1, day: 1, seed: 1, party_at: "city"),
        places: [(key: "city", name: "City", kind: Town, sites: [
            (key: "gate", name: "Gate", kind: Gate),
        ])],
        people: [{people}],
    )"#
        )
    };
    let blank_line = r#"(
        start: (year: 192, month: 1, day: 1, seed: 1, party_at: "inn"),
        places: [(key: "inn", name: "Inn", kind: Town)],
        dialogue: [(bucket: Follower, text: "  ")],
    )"#;
    let cases = [
        (
            "a person in a city with no site",
            city(r#"(key: "a", name: "A", title: "T", at: "city")"#),
            DataError::MissingSite {
                person: "A".to_string(),
                place: "City".to_string(),
            },
        ),
        (
            "a person at a site the city lacks",
            city(r#"(key: "a", name: "A", title: "T", at: "city", site: Some("palace"))"#),
            DataError::UnknownSite {
                person: "A".to_string(),
                place: "City".to_string(),
                site: "palace".to_string(),
            },
        ),
        (
            "a blank dialogue line",
            blank_line.to_string(),
            DataError::BlankDialogue {
                owner: "the general dialogue".to_string(),
            },
        ),
    ];
    for (name, text, expected) in cases {
        assert_eq!(load_world(&text).unwrap_err(), expected, "{name}");
    }
}
