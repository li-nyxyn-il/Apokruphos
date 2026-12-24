//! Divine Favor (levelling, R7): Insights, grave acts and the warning before
//! them, penance, and what each Beyond gives.

use std::collections::BTreeMap;
use varif_core::combat::{to_hit, Fate, Side, Standing, Struck, Wound};
use varif_core::combat::{CombatEvent, Severity};
use varif_core::favor::{Insight, KILL_THE_YIELDED};
use varif_core::{
    beyond_book, load_world, stand_before, Beyond, Command, CommandError, Condition, DebugCommand,
    DialogueTree, Event, MobId, PersonId, SiteId, Terrain, Tongue, TravelMode, World, CHOSEN,
    FAVOURED, FORSAKEN,
};

mod common;
use common::FIRST_LEG;

fn first_leg() -> World {
    let mut world = load_world(FIRST_LEG).expect("the first leg data should load");
    common::without_encounters(&mut world);
    world
}

fn with(standings: &[(Beyond, i32)]) -> World {
    let mut world = first_leg();
    for &(beyond, standing) in standings {
        let set = DebugCommand::SetFavor { beyond, standing };
        world.apply(Command::Debug(set)).unwrap();
    }
    world
}

fn person(world: &World, key: &str) -> PersonId {
    world.person_by_key(key).expect("the person should exist")
}

fn alone(world: &mut World) {
    for person in &mut world.people {
        if !person.is_player() {
            person.in_party = false;
        }
    }
}

fn player(world: &mut World) -> &mut varif_core::Character {
    let id = world.player_id().unwrap();
    world.people[id.index()].sheet.as_mut().unwrap()
}

/// Stands the party at a site of a place by their keys.
fn go(world: &mut World, place: &str, site: &str) {
    let place = world.find_place(place).unwrap();
    let sites = &world.place(place).unwrap().sites;
    let at = sites.iter().position(|s| s.key == site).unwrap();
    let site = Some(SiteId(at as u32));
    let go = DebugCommand::Teleport { place, site };
    world.apply(Command::Debug(go)).unwrap();
}

/// Everyone's standing but `but`'s.
fn others(world: &World, but: Beyond) -> Vec<i32> {
    let all = Beyond::ALL.into_iter().filter(|b| *b != but);
    all.map(|b| world.favor.standing(b)).collect()
}

/// Puts a hub before `key` with one choice that runs `actions`.
fn offer(world: &mut World, key: &str, actions: &str) -> PersonId {
    let id = person(world, key);
    let tree = format!(
        "(entries: [(when: Always, node: \"a\")], nodes: [
            (key: \"a\", line: \"Well?\", hub: true, choices: [
                (text: \"Do it.\", actions: [{actions}], next: Some(\"b\"))]),
            (key: \"b\", line: \"So.\"),
        ])"
    );
    let tree: DialogueTree = ron::from_str(&tree).unwrap();
    world.people[id.index()].tree = Some(tree);
    stand_before(world, id);
    id
}

#[test]
fn the_book_is_whole_and_names_only_the_nine() {
    let book = beyond_book();
    assert_eq!(book.beyonds.len(), Beyond::ALL.len());
    for beyond in Beyond::ALL {
        let def = beyond.def();
        assert!(def.amount > 0 && def.amount % 2 == 0, "{beyond:?}");
        assert!(def.gift.contains("{}"), "{beyond:?}");
        assert_eq!(beyond.gift_at(1) * 2, beyond.gift_at(2));
        assert_eq!(beyond.gift_at(CHOSEN), beyond.gift_at(FAVOURED));
        assert_eq!((beyond.gift_at(0), beyond.gift_at(FORSAKEN)), (0, 0));
    }
    let mut acts: Vec<&str> = book
        .beyonds
        .iter()
        .flat_map(|def| &def.graves)
        .map(|act| act.key.as_str())
        .collect();
    let all = acts.len();
    acts.sort_unstable();
    acts.dedup();
    assert_eq!(acts.len(), all);
    assert!(book.grave_act(KILL_THE_YIELDED).is_some());
    let mut keys: Vec<&str> = book.insights.iter().map(|i| i.key.as_str()).collect();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), book.insights.len());
}

/// Everyone starts Unmarked with all nine, in a new game and in an old save.
#[test]
fn a_new_world_and_an_older_save_stand_at_nought() {
    let world = first_leg();
    let text = ron::to_string(&world).unwrap();
    assert!(!text.contains("favor") && !text.contains("doubt"));
    let back: World = ron::from_str(&text).unwrap();
    assert!(Beyond::ALL.into_iter().all(|b| back.favor.standing(b) == 0));

    let world = with(&[(Beyond::Drake, 2), (Beyond::Ilys, FORSAKEN)]);
    let back: World = ron::from_str(&ron::to_string(&world).unwrap()).unwrap();
    assert_eq!(back, world);
}

#[test]
fn an_insight_raises_one_beyond_once() {
    let mut world = first_leg();
    let id = offer(&mut world, "hest", "Insight(\"eleven-ashore\")");
    for again in [false, true] {
        world.apply(Command::Interact { person: id }).unwrap();
        let events = world.apply(Command::Say { line: 0 }).unwrap();
        let gained = events
            .iter()
            .any(|e| matches!(e, Event::InsightGained { .. }));
        assert_eq!(gained, !again);
        assert_eq!(world.favor.standing(Beyond::Jhaspyr), 1);
        assert!(others(&world, Beyond::Jhaspyr).iter().all(|s| *s == 0));
        if world.conversation.is_some() {
            world.apply(Command::EndConversation).unwrap();
        }
    }
}

/// An ordinary Insight takes no standing past Favoured, and none in the data
/// is the story's own yet.
#[test]
fn study_alone_never_reaches_chosen() {
    let mut world = with(&[(Beyond::Jhaspyr, FAVOURED)]);
    let id = offer(&mut world, "hest", "Insight(\"eleven-ashore\")");
    world.apply(Command::Interact { person: id }).unwrap();
    world.apply(Command::Say { line: 0 }).unwrap();
    assert!(world.favor.insights.contains("eleven-ashore"));
    assert_eq!(world.favor.standing(Beyond::Jhaspyr), FAVOURED);
    let story = |insight: &&Insight| insight.chosen;
    assert_eq!(beyond_book().insights.iter().find(story), None);
}

/// While its Beyond has forsaken the player an Insight does nothing, and is
/// not used up.
#[test]
fn an_insight_waits_for_penance() {
    let mut world = with(&[(Beyond::Grymsiere, FORSAKEN)]);
    let id = offer(&mut world, "hest", "Insight(\"feasts-of-yhlgrym\")");
    let listen = |world: &mut World| {
        stand_before(world, id);
        world.apply(Command::Interact { person: id }).unwrap();
        let events = world.apply(Command::Say { line: 0 }).unwrap();
        world.apply(Command::EndConversation).unwrap();
        events
    };
    listen(&mut world);
    assert_eq!(world.favor.standing(Beyond::Grymsiere), FORSAKEN);
    go(&mut world, "yhlgrym", "krypt");
    world.apply(Command::DoPenance).unwrap();
    let events = listen(&mut world);
    assert_eq!(world.favor.standing(Beyond::Grymsiere), 1);
    let insight = "feasts-of-yhlgrym".to_string();
    assert!(events.contains(&Event::InsightGained { insight }));
    // Once is enough.
    listen(&mut world);
    assert_eq!(world.favor.standing(Beyond::Grymsiere), 1);
}

/// The choice asks again, in a companion's voice or the player's own, and
/// nothing on it is done until the player means it.
#[test]
fn a_grave_choice_warns_first() {
    let mut world = with(&[(Beyond::Drake, 1), (Beyond::Khaska, 1)]);
    let id = offer(
        &mut world,
        "hest",
        "GraveAct(\"break-an-oath\"), SetFlag(\"broken\")",
    );
    let before = others(&world, Beyond::Drake);
    world.apply(Command::Interact { person: id }).unwrap();
    let act = "break-an-oath".to_string();
    let warned = [Event::GraveActWarned { act }];

    assert_eq!(world.apply(Command::Say { line: 0 }).unwrap(), warned);
    assert!(world.talk_warning().unwrap().starts_with("Donold"));
    assert_eq!(world.favor.standing(Beyond::Drake), 1);
    assert!(!world.flags.contains("broken"));
    assert_eq!(world.dialogue_options(id).len(), 2);
    let saved: World = ron::from_str(&ron::to_string(&world).unwrap()).unwrap();
    assert_eq!(saved, world);

    // Thinking better of it goes back to where the talk was.
    let options = |world: &World| world.dialogue_options(id).len();
    world.apply(Command::Say { line: 1 }).unwrap();
    assert_eq!(world.npc_line().as_deref(), Some("Well?"));
    assert_eq!((world.talk_warning(), options(&world)), (None, 1));
    assert_eq!(world.favor.standing(Beyond::Drake), 1);

    alone(&mut world);
    world.apply(Command::Say { line: 0 }).unwrap();
    assert!(world.talk_warning().unwrap().starts_with("You think"));
    assert_eq!(
        world.apply(Command::Say { line: 2 }),
        Err(CommandError::UnknownLine(2))
    );
    world.apply(Command::Say { line: 0 }).unwrap();
    assert_eq!(world.npc_line().as_deref(), Some("So."));
    assert!(world.flags.contains("broken"));
    assert_eq!(world.favor.standing(Beyond::Drake), 0);
    assert_eq!(others(&world, Beyond::Drake), before);
}

/// Each act that a Beyond has turned away for takes its own penance, at that
/// Beyond's own krypt.
#[test]
fn penance_clears_one_act_at_the_right_krypt() {
    let mut world = first_leg();
    let id = offer(&mut world, "hest", "GraveAct(\"rob-the-dead\")");
    for _ in 0..2 {
        world.apply(Command::Interact { person: id }).unwrap();
        world.apply(Command::Say { line: 0 }).unwrap();
        world.apply(Command::Say { line: 0 }).unwrap();
        if world.conversation.is_some() {
            world.apply(Command::EndConversation).unwrap();
        }
        assert_eq!(world.favor.standing(Beyond::Grymsiere), FORSAKEN);
    }
    let refused = Err(CommandError::NoPenanceHere);
    go(&mut world, "yhlgrym", "inn");
    assert_eq!(world.apply(Command::DoPenance), refused);
    go(&mut world, "atzhaim", "drake");
    assert_eq!(world.krypt_here(), Some(Beyond::Drake));
    assert_eq!(world.apply(Command::DoPenance), refused);

    go(&mut world, "yhlgrym", "krypt");
    let open = Condition::Favor {
        beyond: Beyond::Grymsiere,
        at_least: 0,
    };
    for (standing, done) in [(FORSAKEN, false), (0, true)] {
        assert_eq!(world.penance_here(), Some(Beyond::Grymsiere));
        assert!(!open.holds(&world, id));
        world.apply(Command::DoPenance).unwrap();
        assert_eq!(world.favor.standing(Beyond::Grymsiere), standing);
        assert_eq!(open.holds(&world, id), done);
    }
    assert_eq!(world.apply(Command::DoPenance), refused);
}

/// A fight with Jhonnohj that he has lost, one way or the other.
fn lost_by(standing: Standing) -> (World, varif_core::combat::ActorKey) {
    let mut world = first_leg();
    let id = person(&world, "jhonnohj");
    stand_before(&mut world, id);
    world.apply(Command::BeginFight { person: id }).unwrap();
    let active = world.fight.as_mut().unwrap();
    let key = *active.people.iter().find(|(_, who)| **who == id).unwrap().0;
    for (k, f) in &mut active.fight.fighters {
        if *k == key {
            f.standing = standing;
        }
    }
    let plans = BTreeMap::new();
    world.apply(Command::SubmitPlans { plans }).unwrap();
    (world, key)
}

#[test]
fn killing_someone_who_yielded_warns_and_then_offends_the_phionyx() {
    let (mut world, fighter) = lost_by(Standing::Yielded);
    let id = person(&world, "jhonnohj");
    let fate = Fate::Kill;
    let kill = Command::ChooseFate { fighter, fate };
    let act = KILL_THE_YIELDED.to_string();
    let warned = [Event::GraveActWarned { act }];
    assert_eq!(world.apply(kill.clone()).unwrap(), warned);
    assert!(world.fate_warning().is_some());
    assert!(!world.person(id).unwrap().dead);
    assert_eq!(world.favor.standing(Beyond::Phionyx), 0);

    // The player can still spare them.
    let mut spared = world.clone();
    let fate = Fate::Leave;
    spared.apply(Command::ChooseFate { fighter, fate }).unwrap();
    assert_eq!(spared.favor, Default::default());

    world.apply(kill).unwrap();
    assert!(world.person(id).unwrap().dead && world.fight.is_none());
    assert_eq!(world.favor.standing(Beyond::Phionyx), FORSAKEN);
    assert!(others(&world, Beyond::Phionyx).iter().all(|s| *s == 0));

    // Killing one who fell fighting offends nobody.
    let (mut world, fighter) = lost_by(Standing::Downed);
    let fate = Fate::Kill;
    world.apply(Command::ChooseFate { fighter, fate }).unwrap();
    assert!(world.fight.is_none());
    assert_eq!(world.favor, Default::default());
}

// ---- the gifts, at nothing, half and whole ----------------------------------

const RISING: [i32; 5] = [FORSAKEN, 0, 1, 2, CHOSEN];

#[test]
fn the_grymsiere_heals_the_players_wounds_faster() {
    let days = |standing: i32, key: &str| {
        let mut world = with(&[(Beyond::Grymsiere, standing)]);
        let id = person(&world, key);
        for one in &mut world.people {
            if let Some(sheet) = one.sheet.as_mut() {
                sheet.skills.clear();
            }
        }
        let sheet = world.people[id.index()].sheet.as_mut().unwrap();
        sheet.wounds = vec![Wound::new(Severity::Grave, 100)];
        let start = world.date;
        while !world.people[id.index()]
            .sheet
            .as_ref()
            .unwrap()
            .wounds
            .is_empty()
        {
            let minutes = 24 * 60;
            let pass = DebugCommand::AdvanceMinutes { minutes };
            world.apply(Command::Debug(pass)).unwrap();
        }
        world.date.days_since(start)
    };
    let plain = days(0, "pylgrym");
    let healed = RISING.map(|standing| days(standing, "pylgrym"));
    let faster = |tenths: u32| (plain * 10).div_ceil(10 + tenths);
    let (half, whole) = (faster(1), faster(2));
    assert_eq!(healed, [plain, plain, half, whole, whole]);
    assert_eq!(days(2, "donold"), days(0, "donold"));
}

#[test]
fn the_phionyx_mends_the_player_overnight() {
    let gained = RISING.map(|standing| {
        let mut world = with(&[(Beyond::Phionyx, standing)]);
        player(&mut world).health = 50;
        go(&mut world, "yhlgrym", "inn");
        world.apply(Command::Sleep).unwrap();
        player(&mut world).health - 50
    });
    assert_eq!(gained, [0, 0, 2, 4, 4]);
    // Never past what they can have.
    let mut world = with(&[(Beyond::Phionyx, 2)]);
    let most = player(&mut world).max_health();
    player(&mut world).health = most - 1;
    go(&mut world, "yhlgrym", "inn");
    world.apply(Command::Sleep).unwrap();
    assert_eq!(player(&mut world).health, most);
}

/// The fatigue `minutes` of travel cost the player from `hour` on.
fn tired(world: &mut World, hour: u32, terrain: Terrain, minutes: u32) -> u32 {
    use varif_core::fatigue::Activity;
    let mode = TravelMode::OnFoot;
    let sheet = player(world);
    (sheet.fatigue, sheet.fatigue_carry) = (100, 0);
    (world.hour, world.minute) = (hour, 0);
    world.activity = Activity::Travel { mode, terrain };
    let pass = DebugCommand::AdvanceMinutes { minutes };
    world.apply(Command::Debug(pass)).unwrap();
    let sheet = player(world);
    (100 - sheet.fatigue) * 60_000 + sheet.fatigue_carry
}

#[test]
fn drake_eases_rough_ground_and_jhaspyr_the_day() {
    let cost = |beyond: Beyond, hour: u32, terrain: Terrain| {
        RISING.map(|standing| {
            let mut world = with(&[(beyond, standing)]);
            tired(&mut world, hour, terrain, 120)
        })
    };
    // Two hours on foot: 1 point on a road and 2 on rough ground.
    let point = 60_000;
    let less = |whole: u32, percent: u32| whole * (100 - percent) / 100;
    let rough = 2 * point;
    let (half, whole) = (less(rough, 10), less(rough, 20));
    let drake = Beyond::Drake;
    assert_eq!(
        cost(drake, 11, Terrain::Rough),
        [rough, rough, half, whole, whole]
    );
    assert_eq!(cost(drake, 11, Terrain::Road), [point; 5]);

    let sun = Beyond::Jhaspyr;
    let (half, whole) = (less(point, 5), less(point, 10));
    assert_eq!(
        cost(sun, 11, Terrain::Road),
        [point, point, half, whole, whole]
    );
    assert_eq!(cost(sun, 0, Terrain::Road), [point; 5]);
}

/// Across a sunrise the light is counted by the minute, so the hours can be
/// cut up any way.
#[test]
fn daylight_is_counted_by_the_minute() {
    let mut world = with(&[(Beyond::Jhaspyr, 2)]);
    let whole = tired(&mut world.clone(), 4, Terrain::Road, 6 * 60);
    assert!(whole < 3 * 60_000 && whole > 3 * 54_000);
    tired(&mut world, 4, Terrain::Road, 0);
    for _ in 0..6 * 60 / 5 {
        let pass = DebugCommand::AdvanceMinutes { minutes: 5 };
        world.apply(Command::Debug(pass)).unwrap();
    }
    let sheet = player(&mut world);
    assert_eq!((100 - sheet.fatigue) * 60_000 + sheet.fatigue_carry, whole);
}

#[test]
fn khaska_adds_a_fifth_to_study_and_nothing_to_talk() {
    let learned = RISING.map(|standing| {
        let mut world = with(&[(Beyond::Khaska, standing)]);
        world.camped = true;
        let lessons = world.lessons();
        let tongues = lessons.iter().map(|lesson| lesson.tongue);
        let least = |tongue: &Tongue| player(&mut world).tongue_learned(*tongue);
        let tongue = tongues.min_by_key(least).unwrap();
        let mut learned = 0;
        for _ in 0..10 {
            // Back to the bottom of a level each time, short of the free
            // hundredths that come with the next.
            let sheet = player(&mut world);
            sheet.set_tongue_level(tongue, 4);
            (sheet.studied_on, sheet.fatigue) = (None, 100);
            let had = sheet.tongue_learned(tongue);
            world.evening_spent_at = None;
            world.apply(Command::Study { tongue }).unwrap();
            learned += player(&mut world).tongue_learned(tongue) - had;
        }
        learned
    });
    // Ten evenings teach 20, and each tenth more of that is 2.
    assert_eq!(learned, [20, 20, 22, 24, 24]);
}

#[test]
fn khodos_steadies_the_first_blow() {
    let chances = RISING.map(|standing| {
        let mut world = with(&[(Beyond::Khodos, standing)]);
        player(&mut world).fatigue = 100;
        let id = person(&world, "jhonnohj");
        stand_before(&mut world, id);
        world.apply(Command::BeginFight { person: id }).unwrap();
        let chance = |world: &World| {
            let active = world.fight.as_ref().unwrap();
            let who = |id| active.people.iter().find(|(_, who)| **who == id).unwrap().0;
            let fighters = &active.fight.fighters;
            let me = &fighters[who(world.player_id().unwrap())];
            to_hit(me, &fighters[who(id)], false)
        };
        let first = chance(&world);
        let plans = BTreeMap::new();
        world.apply(Command::SubmitPlans { plans }).unwrap();
        (first, chance(&world))
    });
    let (first, second): (Vec<u32>, Vec<u32>) = chances.into_iter().unzip();
    let plain = first[0];
    assert_eq!(first, [plain, plain, plain + 5, plain + 10, plain + 10]);
    assert_eq!(second, [second[0]; 5]);
}

#[test]
fn ilys_spares_a_fifth_of_what_spirits_drain() {
    // One wraith strikes the player for many rounds.
    let drained = |standing: i32| -> (u32, u32) {
        let mut world = with(&[(Beyond::Ilys, standing)]);
        let mob = MobId::new("mahni");
        world.apply(Command::MeetMobs { mob, count: 1 }).unwrap();
        let me = world.player_id().unwrap();
        let active = world.fight.as_mut().unwrap();
        let key = *active.people.iter().find(|(_, who)| **who == me).unwrap().0;
        active.fight.fighters.get_mut(&key).unwrap().resilience = 100_000;
        let fight = &mut active.fight;
        let (mut hits, mut drained) = (0, 0);
        for _ in 0..200 {
            let plans = varif_core::combat::plan_side(fight, Side(1)).orders();
            if fight.outcome.is_some() {
                break;
            }
            for event in fight.resolve_round(&plans).unwrap() {
                if let CombatEvent::AttackResolved {
                    target,
                    hit: true,
                    damage,
                    struck: Struck::Resilience,
                    ..
                } = event
                {
                    if target == key {
                        hits += 1;
                        drained += damage;
                    }
                }
            }
        }
        (hits, drained)
    };
    let (hits, plain) = drained(0);
    assert!(hits > 20, "{hits}");
    assert_eq!(drained(FORSAKEN), (hits, plain));
    for (standing, percent) in [(1, 10), (2, 20), (CHOSEN, 20)] {
        assert_eq!(drained(standing), (hits, plain - plain * percent / 100));
    }
}

#[test]
fn demios_shakes_people_and_beasts() {
    let morale = |standing: i32, beast: bool| {
        let mut world = with(&[(Beyond::Demios, standing)]);
        if beast {
            let mob = MobId::new("wolf");
            world.apply(Command::MeetMobs { mob, count: 2 }).unwrap();
        } else {
            let person = person(&world, "jhonnohj");
            stand_before(&mut world, person);
            world.apply(Command::BeginFight { person }).unwrap();
        }
        let fight = &world.fight.as_ref().unwrap().fight;
        let of = |side: Side| {
            let mut keys = fight.fighters.values().filter(move |f| f.side == side);
            fight.ai.profiles[&keys.next().unwrap().key].morale
        };
        (of(Side(0)), of(Side(1)))
    };
    for beast in [false, true] {
        let (ours, theirs) = morale(0, beast);
        let shaken = RISING.map(|standing| {
            let (party, foes) = morale(standing, beast);
            assert_eq!(party, ours);
            theirs - foes
        });
        assert_eq!(shaken, [0, 0, 5, 10, 10]);
    }
}
