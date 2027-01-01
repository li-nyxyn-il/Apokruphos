//! Followers can leave (Casimir, 1 Dec 2026): dismissal is a dialogue action,
//! it marks the person as dismissed until they are recruited again, and it
//! gives back what joining set aside. Then they walk home (step 12a).

mod common;
use common::FIRST_LEG;
use varif_core::{
    load_world, time_on_foot, Action, Choice, Command, CommandError, Condition, DialogueTree,
    Entry, Event, FactionId, GameMinutes, Node, PersonId, Role, World,
};

/// The real data, with no road encounters to stop the walks these tests
/// take.
fn first_leg() -> World {
    let mut world = load_world(FIRST_LEG).unwrap();
    common::without_encounters(&mut world);
    world
}

fn person(world: &World, key: &str) -> PersonId {
    PersonId(world.people.iter().position(|p| p.key == key).unwrap() as u32)
}

/// Travels to `stop`, eight hours at a time.
fn travel(world: &mut World, stop: &str) {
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

fn node(key: &str, actions: Vec<Action>) -> Node {
    Node {
        key: key.into(),
        line: format!("{key} line"),
        sprite: None,
        choices: vec![Choice {
            text: "go".into(),
            when: Condition::Always,
            actions,
            next: None,
        }],
        hub: false,
        by: None,
    }
}

/// Dismissed people are asked back; followers are sent home; anyone else is
/// asked to join.
fn tree() -> DialogueTree {
    let entry = |when, node: &str| Entry {
        when,
        node: node.into(),
    };
    DialogueTree {
        entries: vec![
            entry(Condition::Dismissed, "again"),
            entry(Condition::IsFollower, "follower"),
            entry(Condition::Always, "start"),
        ],
        nodes: vec![
            node("start", vec![Action::Recruit]),
            node("follower", vec![Action::Dismiss]),
            node("again", vec![Action::Recruit]),
        ],
    }
}

/// Gives `who` the test tree and makes them glad to talk.
fn ready(world: &mut World, who: PersonId) {
    world.people[who.index()].tree = Some(tree());
    world
        .apply(Command::SetAttitude {
            person: who,
            index: 100,
        })
        .unwrap();
    let faction = world
        .person(who)
        .unwrap()
        .sheet
        .as_ref()
        .unwrap()
        .primary
        .clone();
    if faction != FactionId::PLAYER {
        world
            .apply(Command::SetHostility {
                from: faction,
                toward: FactionId::PLAYER,
                index: 100,
            })
            .unwrap();
    }
}

/// Opens a conversation with `who` and takes its one choice.
fn talk(world: &mut World, who: PersonId) -> Vec<Event> {
    let opened = world.apply(Command::Interact { person: who }).unwrap();
    assert!(
        matches!(opened[0], Event::ConversationOpened { .. }),
        "{opened:?}"
    );
    world.apply(Command::Say { line: 0 }).unwrap()
}

/// The party at Yhlgrym, standing where Bren is, with Bren ready to talk.
fn with_bren() -> (World, PersonId) {
    let mut world = first_leg();
    travel(&mut world, "falls");
    travel(&mut world, "yhlgrym");
    let bren = person(&world, "bren");
    ready(&mut world, bren);
    let site = world.current_site(bren).unwrap().1.unwrap();
    if world.party_site != Some(site) {
        world.apply(Command::Walk { to: site }).unwrap();
    }
    (world, bren)
}

fn follower(world: &World, who: PersonId) -> bool {
    world.person(who).unwrap().is_follower()
}

/// Dismissal gives back the role, faction and post from before joining, and
/// the dismissed follower then walks home to where their schedule puts them.
#[test]
fn dismissal_gives_back_the_role_faction_and_post_from_before_joining() {
    let (mut world, bren) = with_bren();
    let before = world.person(bren).unwrap().clone();

    let events = talk(&mut world, bren);
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::Recruited { person, .. } if *person == bren)));
    assert!(follower(&world, bren));
    let sheet = world.person(bren).unwrap().sheet.as_ref().unwrap();
    assert!(sheet.secondary.contains(&FactionId::PLAYER));

    travel(&mut world, "falls");
    let falls = world.party_at;
    let events = talk(&mut world, bren);
    assert!(events.iter().any(|e| matches!(
        e,
        Event::Dismissed { person, at, .. } if *person == bren && *at == falls
    )));

    let after = world.person(bren).unwrap();
    assert!(!after.in_party);
    assert!(after.dismissed);
    assert!(!after.is_follower());
    let (sheet, was) = (
        after.sheet.as_ref().unwrap(),
        before.sheet.as_ref().unwrap(),
    );
    assert_eq!(sheet.primary, was.primary);
    assert_eq!(
        sheet.secondary, was.secondary,
        "the player's faction is let go"
    );
    assert_eq!(
        sheet.role,
        Role::Npc {
            follower: false,
            attitude: 100
        },
        "the attitude earned while following is kept"
    );
    assert_eq!((after.at, after.site), (before.at, before.site), "the post");
    assert_eq!(after.recruitable, before.recruitable);
    assert_eq!(after.schedule, before.schedule, "the schedule was kept");

    // Then Bren walks home to where the schedule puts them.
    let here = world.party_site;
    assert_eq!(
        world.current_site(bren),
        Some((falls, here)),
        "still here at once"
    );
    assert!(world.nearby_npcs().contains(&bren));
    // Still on the road an hour before reaching Yhlgrym.
    let home = world.road_between(falls, before.at).unwrap();
    let hours = time_on_foot(home.length).whole_hours() - 1;
    world.apply(Command::Wait { hours }).unwrap();
    assert_eq!(world.current_site(bren), None, "on the road home");
    world.apply(Command::Wait { hours: 1 }).unwrap();
    let schedule = world.person(bren).unwrap().schedule.clone();
    let next = schedule.at(world.absolute_hour()).unwrap();
    assert_eq!(world.current_site(bren), Some((next.place, next.site)));
}

#[test]
fn the_dismissed_mark_opens_a_way_back_and_recruiting_clears_it() {
    let (mut world, bren) = with_bren();
    talk(&mut world, bren);
    travel(&mut world, "falls");
    talk(&mut world, bren);
    assert!(world.person(bren).unwrap().dismissed);

    let opened = world.apply(Command::Interact { person: bren }).unwrap();
    assert!(matches!(
        &opened[0],
        Event::ConversationOpened { opening, .. } if opening == "again line"
    ));
    world.apply(Command::Say { line: 0 }).unwrap();
    let back = world.person(bren).unwrap();
    assert!(back.in_party && !back.dismissed);
    assert!(follower(&world, bren));
}

#[test]
fn a_save_taken_while_following_restores_the_same_way() {
    let run = |save_on_the_way: bool| {
        let (mut world, bren) = with_bren();
        talk(&mut world, bren);
        travel(&mut world, "falls");
        if save_on_the_way {
            world = World::from_ron(&world.to_ron().unwrap()).unwrap();
        }
        talk(&mut world, bren);
        world
    };
    assert_eq!(run(true), run(false));
}

#[test]
fn a_follower_from_the_start_stops_following_and_stays_put() {
    let mut world = first_leg();
    let donold = person(&world, "donold");
    ready(&mut world, donold);
    travel(&mut world, "falls");
    let falls = world.party_at;

    talk(&mut world, donold);
    let after = world.person(donold).unwrap();
    assert!(!after.in_party && after.dismissed && !after.is_follower());
    world.apply(Command::Wait { hours: 24 }).unwrap();
    assert_eq!(world.current_site(donold).map(|(at, _)| at), Some(falls));
}

/// The factions of `who`: the primary, then the secondaries.
fn factions(world: &World, who: PersonId) -> (FactionId, Vec<FactionId>) {
    let sheet = world.person(who).unwrap().sheet.as_ref().unwrap();
    (sheet.primary.clone(), sheet.secondary.clone())
}

/// Donold goes back to the Audsens (Casimir, 21 Dec 2026), however often he
/// is asked back and sent off again, and loading a save doesn't undo it.
#[test]
fn a_follower_from_the_start_lets_go_of_the_players_faction() {
    let mut world = first_leg();
    let donold = person(&world, "donold");
    ready(&mut world, donold);
    let audsen_only = (FactionId::AUDSEN, vec![]);
    let with_player = (FactionId::AUDSEN, vec![FactionId::PLAYER]);
    assert_eq!(factions(&world, donold), with_player);

    for _ in 0..2 {
        talk(&mut world, donold);
        assert_eq!(factions(&world, donold), audsen_only, "dismissed");
        world = World::from_ron(&world.to_ron().unwrap()).unwrap();
        assert_eq!(factions(&world, donold), audsen_only, "loaded");

        talk(&mut world, donold);
        assert!(follower(&world, donold));
        assert_eq!(factions(&world, donold), with_player, "asked back");
    }
}

/// Only the player's faction is let go; any other they hold is their own.
#[test]
fn a_follower_from_the_start_keeps_their_other_factions() {
    let mut world = first_leg();
    let donold = person(&world, "donold");
    ready(&mut world, donold);
    let sheet = world.people[donold.index()].sheet.as_mut().unwrap();
    sheet.secondary.push(FactionId::ECUMENCI);

    talk(&mut world, donold);
    assert_eq!(
        factions(&world, donold),
        (FactionId::AUDSEN, vec![FactionId::ECUMENCI])
    );
}

#[test]
fn only_a_follower_can_be_dismissed() {
    let (mut world, bren) = with_bren();
    world.people[bren.index()].tree = Some(DialogueTree {
        entries: vec![Entry {
            when: Condition::Always,
            node: "start".into(),
        }],
        nodes: vec![node("start", vec![Action::Dismiss])],
    });
    world.apply(Command::Interact { person: bren }).unwrap();
    let before = world.clone();
    assert!(matches!(
        world.apply(Command::Say { line: 0 }),
        Err(CommandError::ActionFailed(_))
    ));
    assert_eq!(world, before);
}
