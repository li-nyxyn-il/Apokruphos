//! Haunting (combat spec 9.1, milestone C8): the three ways a haunt starts,
//! the flat debuff and its cap, the spirit coming back after nights in the
//! mountains or when new wraiths are met, and how a haunt ends.

use std::collections::BTreeMap;
use varif_core::combat::{
    ActorKey, CombatEvent, DefeatTable, Fate, FateRule, FightCause, HauntSource, HauntState, Order,
    Plan, Side, Standing, HAUNT_RESILIENCE_PENALTY, MAX_HAUNT_PENALTY, MOUNTAIN_ELEVATION,
};
use varif_core::{load_world, Command, CommandError, Event, MobId, World};

mod common;
use common::FIRST_LEG;

fn world() -> World {
    load_world(FIRST_LEG).expect("the first leg data should load")
}

fn meet(world: &mut World, id: &str, count: u8) -> Vec<Event> {
    world
        .apply(Command::MeetMobs {
            mob: MobId::new(id),
            count,
        })
        .unwrap()
}

fn no_plans() -> Command {
    Command::SubmitPlans {
        plans: BTreeMap::new(),
    }
}

fn max_resilience(world: &World) -> u32 {
    let player = world.player_id().unwrap();
    world.people[player.index()]
        .sheet
        .as_ref()
        .unwrap()
        .max_resilience()
}

/// Every party fighter in the fight in progress goes down.
fn party_falls(world: &mut World) {
    let active = world.fight.as_mut().unwrap();
    for f in active.fight.fighters.values_mut() {
        if f.side == Side::PARTY {
            f.health = 0;
            f.standing = Standing::Downed;
        }
    }
}

/// Every foe in the fight in progress goes down; `banish` makes it a rite's
/// work.
fn foes_fall(world: &mut World, banish: bool) {
    let active = world.fight.as_mut().unwrap();
    for f in active.fight.fighters.values_mut() {
        if f.side != Side::PARTY {
            f.health = 0;
            f.standing = Standing::Downed;
            f.banished = banish;
        }
    }
}

/// A haunt started the way the spec's first cause says: a mahni beats the
/// party at night.
fn haunted_by_a_defeat(world: &mut World) -> Vec<Event> {
    world.hour = 23;
    meet(world, "mahni", 1);
    party_falls(world);
    world.apply(no_plans()).unwrap()
}

fn set_party_elevation(world: &mut World, metres: Option<u32>) {
    let at = world.party_at;
    world.places[at.0 as usize].elevation = metres;
}

/// Waits until the next midnight has passed, and a minute more.
fn pass_the_night(world: &mut World) -> Vec<Event> {
    let minutes = (24 - world.hour) * 60 - world.minute + 1;
    world
        .advance(minutes, varif_core::AdvanceKind::Spend)
        .events
}

fn attacked(events: &[Event]) -> bool {
    events.iter().any(|e| {
        matches!(
            e,
            Event::FightBegan {
                cause: FightCause::Haunt { .. },
                ..
            }
        )
    })
}

// ---- starting a haunt ---------------------------------------------------------

#[test]
fn wraiths_that_beat_the_party_haunt_the_player() {
    let mut world = world();
    let before = max_resilience(&world);
    let events = haunted_by_a_defeat(&mut world);
    assert!(events.iter().any(|e| matches!(
        e,
        Event::HauntStarted { mob, source: HauntSource::WraithDefeat, .. } if mob.as_str() == "mahni"
    )));
    assert!(world.fight.is_none());
    assert_eq!(world.haunts.len(), 1);
    let haunt = &world.haunts[0];
    assert_eq!(haunt.state, HauntState::Dormant);
    assert_eq!(haunt.mountain_nights, 0);
    assert_eq!(haunt.started_on, world.date);
    assert_eq!(max_resilience(&world), before - HAUNT_RESILIENCE_PENALTY);
    let player = world.player_id().unwrap();
    let sheet = world.people[player.index()].sheet.as_ref().unwrap();
    assert!(sheet.resilience <= sheet.max_resilience());
}

#[test]
fn a_party_that_runs_from_wraiths_is_not_haunted() {
    let mut world = world();
    world.hour = 23;
    meet(&mut world, "mahni", 1);
    let active = world.fight.as_mut().unwrap();
    for f in active.fight.fighters.values_mut() {
        if f.side == Side::PARTY {
            f.standing = Standing::Fled;
        }
    }
    world.apply(no_plans()).unwrap();
    assert!(world.fight.is_none());
    assert!(world.haunts.is_empty());
}

#[test]
fn a_slain_kryptid_body_haunts_the_player() {
    let mut world = world();
    meet(&mut world, "whyndigo", 1);
    let key = *world.fight.as_ref().unwrap().mobs.keys().next().unwrap();
    foes_fall(&mut world, false);
    world.apply(no_plans()).unwrap();
    let events = world
        .apply(Command::ChooseFate {
            fighter: key,
            fate: Fate::Kill,
        })
        .unwrap();
    assert!(events.iter().any(|e| matches!(
        e,
        Event::HauntStarted { source: HauntSource::KryptidBodySlain, mob, .. } if mob.as_str() == "whyndigo"
    )));
    assert_eq!(world.haunts.len(), 1);
}

#[test]
fn a_kryptid_left_alive_does_not_haunt() {
    let mut world = world();
    meet(&mut world, "whyndigo", 1);
    let key = *world.fight.as_ref().unwrap().mobs.keys().next().unwrap();
    foes_fall(&mut world, false);
    world.apply(no_plans()).unwrap();
    world
        .apply(Command::ChooseFate {
            fighter: key,
            fate: Fate::Leave,
        })
        .unwrap();
    assert!(world.haunts.is_empty());
}

#[test]
fn a_rite_performed_wrongly_haunts_the_player_once_per_spirit() {
    let mut world = world();
    world.hour = 23;
    meet(&mut world, "mahni", 1);
    let player = world.player_id().unwrap();
    let active = world.fight.as_mut().unwrap();
    let me = *active
        .people
        .iter()
        .find(|(_, id)| **id == player)
        .unwrap()
        .0;
    let spirit = *active.mobs.keys().next().unwrap();
    // Put the spirit in reach and make it hard to banish, so that rites can
    // be tried round after round.
    let cell = active.fight.fighters[&me].cell;
    let s = active.fight.fighters.get_mut(&spirit).unwrap();
    s.cell = varif_core::combat::Cell::new(cell.x + 1, cell.y);
    s.health = 100_000;
    s.max_health = 100_000;

    let mut wrong = 0;
    for _ in 0..40 {
        let Some(active) = world.fight.as_mut() else {
            break;
        };
        // Nor is the player drained to nothing.
        active.fight.fighters.get_mut(&me).unwrap().resilience = 100;
        let plans: BTreeMap<ActorKey, Plan> =
            [(me, Plan::of([Order::Rite { target: spirit }]))].into();
        let events = world.apply(Command::SubmitPlans { plans }).unwrap();
        for e in &events {
            if let Event::FightRound { events, .. } = e {
                wrong += events
                    .iter()
                    .filter(|c| matches!(c, CombatEvent::RiteResolved { correct: false, .. }))
                    .count();
            }
        }
        if wrong >= 2 {
            break;
        }
    }
    assert!(wrong >= 2, "the test needs two wrong rites, saw {wrong}");
    let started: Vec<_> = world
        .haunts
        .iter()
        .filter(|h| h.source == HauntSource::IncorrectRite)
        .collect();
    assert_eq!(started.len(), 1, "one spirit haunts once");
    assert_eq!(started[0].mob.as_str(), "mahni");
}

#[test]
fn the_player_never_chooses_haunt() {
    let mut world = world();
    meet(&mut world, "whyndigo", 1);
    let key = *world.fight.as_ref().unwrap().mobs.keys().next().unwrap();
    foes_fall(&mut world, false);
    world.apply(no_plans()).unwrap();
    assert_eq!(
        world.apply(Command::ChooseFate {
            fighter: key,
            fate: Fate::Haunt,
        }),
        Err(CommandError::HauntIsNotAChoice)
    );
}

#[test]
fn only_the_player_can_be_given_haunt() {
    let haunt = FateRule {
        allowed: vec![Fate::Haunt],
        default: Fate::Haunt,
    };
    let table = DefeatTable {
        player: haunt.clone(),
        followers: haunt,
    };
    assert!(table.problem().is_some());
    let table = DefeatTable {
        player: FateRule {
            allowed: vec![Fate::Haunt, Fate::Leave],
            default: Fate::Haunt,
        },
        ..DefeatTable::default()
    };
    assert_eq!(table.problem(), None);
    assert!(table.haunts());
}

// ---- the debuff -----------------------------------------------------------------

#[test]
fn haunts_stack_up_to_the_cap() {
    let mut world = world();
    let before = max_resilience(&world);
    for n in 1..=4u32 {
        haunted_by_a_defeat(&mut world);
        assert_eq!(world.haunts.len(), n as usize);
        let want = (n * HAUNT_RESILIENCE_PENALTY).min(MAX_HAUNT_PENALTY);
        assert_eq!(world.haunt_debuff(), want);
        assert_eq!(max_resilience(&world), before - want);
    }
    // Ending one of four still leaves three, at the cap.
    let first = world.haunts[0].spirit;
    world.apply(Command::LiftHaunt { spirit: first }).unwrap();
    assert_eq!(max_resilience(&world), before - MAX_HAUNT_PENALTY);
    let rest: Vec<u32> = world.haunts.iter().map(|h| h.spirit).collect();
    for spirit in rest {
        world.apply(Command::LiftHaunt { spirit }).unwrap();
    }
    assert_eq!(max_resilience(&world), before);
}

#[test]
fn a_proper_rite_lifts_a_haunt() {
    let mut world = world();
    haunted_by_a_defeat(&mut world);
    let spirit = world.haunts[0].spirit;
    let events = world.apply(Command::LiftHaunt { spirit }).unwrap();
    assert!(matches!(events[..], [Event::HauntEnded { spirit: s, .. }] if s == spirit));
    assert!(world.haunts.is_empty());
    assert_eq!(
        world.apply(Command::LiftHaunt { spirit }),
        Err(CommandError::UnknownHaunt(spirit))
    );
}

// ---- coming back ------------------------------------------------------------------

#[test]
fn two_mountain_nights_in_a_row_bring_the_spirit_back() {
    let mut world = world();
    haunted_by_a_defeat(&mut world);
    set_party_elevation(&mut world, Some(MOUNTAIN_ELEVATION));

    let events = pass_the_night(&mut world);
    assert!(!attacked(&events), "one night is not enough");
    assert_eq!(world.haunts[0].mountain_nights, 1);

    let events = pass_the_night(&mut world);
    assert!(attacked(&events));
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::HauntReemerged { mob, .. } if mob.as_str() == "mahni")));
    let active = world.fight.as_ref().unwrap();
    assert_eq!(active.haunters.len(), 1);
    assert_eq!(world.haunts[0].state, HauntState::Reemerged);
    assert_eq!(world.haunts[0].mountain_nights, 0);
}

#[test]
fn a_night_on_low_ground_starts_the_count_again() {
    let mut world = world();
    haunted_by_a_defeat(&mut world);
    set_party_elevation(&mut world, Some(MOUNTAIN_ELEVATION + 500));
    assert!(!attacked(&pass_the_night(&mut world)));
    set_party_elevation(&mut world, Some(MOUNTAIN_ELEVATION - 1));
    assert!(!attacked(&pass_the_night(&mut world)));
    assert_eq!(world.haunts[0].mountain_nights, 0);
    set_party_elevation(&mut world, Some(MOUNTAIN_ELEVATION));
    assert!(!attacked(&pass_the_night(&mut world)));
    assert!(attacked(&pass_the_night(&mut world)));
}

#[test]
fn a_spirit_beaten_without_a_rite_goes_quiet_and_still_haunts() {
    let mut world = world();
    haunted_by_a_defeat(&mut world);
    let spirit = world.haunts[0].spirit;
    set_party_elevation(&mut world, Some(MOUNTAIN_ELEVATION));
    pass_the_night(&mut world);
    assert!(attacked(&pass_the_night(&mut world)));
    foes_fall(&mut world, false);
    let events = world.apply(no_plans()).unwrap();
    assert!(
        !events.iter().any(|e| matches!(e, Event::FatesDue { .. })),
        "a haunting spirit gets no fate"
    );
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::HauntDormant { spirit: s, .. } if *s == spirit)));
    assert!(world.fight.is_none());
    assert_eq!(world.haunts.len(), 1);
    assert_eq!(world.haunts[0].state, HauntState::Dormant);
    assert_eq!(world.haunts[0].mountain_nights, 0);
}

#[test]
fn a_haunter_that_wins_again_does_not_haunt_twice() {
    let mut world = world();
    haunted_by_a_defeat(&mut world);
    set_party_elevation(&mut world, Some(MOUNTAIN_ELEVATION));
    pass_the_night(&mut world);
    assert!(attacked(&pass_the_night(&mut world)));
    party_falls(&mut world);
    let events = world.apply(no_plans()).unwrap();
    assert!(!events
        .iter()
        .any(|e| matches!(e, Event::HauntStarted { .. })));
    assert_eq!(world.haunts.len(), 1);
    assert_eq!(world.haunts[0].state, HauntState::Dormant);
}

#[test]
fn banishing_a_haunting_spirit_ends_its_haunt() {
    let mut world = world();
    let before = max_resilience(&world);
    haunted_by_a_defeat(&mut world);
    set_party_elevation(&mut world, Some(MOUNTAIN_ELEVATION));
    pass_the_night(&mut world);
    assert!(attacked(&pass_the_night(&mut world)));
    foes_fall(&mut world, true);
    let events = world.apply(no_plans()).unwrap();
    assert!(events.iter().any(|e| matches!(e, Event::HauntEnded { .. })));
    assert!(world.haunts.is_empty());
    assert_eq!(max_resilience(&world), before);
}

#[test]
fn meeting_new_wraiths_brings_every_quiet_haunter_back() {
    let mut world = world();
    haunted_by_a_defeat(&mut world);
    haunted_by_a_defeat(&mut world);
    let events = meet(&mut world, "mahni", 1);
    let back = events
        .iter()
        .filter(|e| matches!(e, Event::HauntReemerged { .. }))
        .count();
    assert_eq!(back, 2);
    let active = world.fight.as_ref().unwrap();
    assert_eq!(active.haunters.len(), 2);
    let foes = active
        .fight
        .fighters
        .values()
        .filter(|f| f.side != Side::PARTY)
        .count();
    assert_eq!(foes, 3);
    assert!(world
        .haunts
        .iter()
        .all(|h| h.state == HauntState::Reemerged));
}

#[test]
fn meeting_animals_leaves_a_haunt_quiet() {
    let mut world = world();
    haunted_by_a_defeat(&mut world);
    let events = meet(&mut world, "wolf", 2);
    assert!(!events
        .iter()
        .any(|e| matches!(e, Event::HauntReemerged { .. })));
    assert_eq!(world.haunts[0].state, HauntState::Dormant);
}

// ---- the same game twice ------------------------------------------------------------

#[test]
fn the_same_seed_and_commands_give_the_same_haunt_log() {
    let play = || {
        let mut world = world();
        let mut log = haunted_by_a_defeat(&mut world);
        set_party_elevation(&mut world, Some(MOUNTAIN_ELEVATION));
        log.extend(pass_the_night(&mut world));
        log.extend(pass_the_night(&mut world));
        log.extend(world.apply(Command::AutoResolve).unwrap());
        log.extend(meet(&mut world, "mahni", 2));
        log.extend(world.apply(Command::AutoResolve).unwrap());
        (format!("{log:?}"), format!("{:?}", world.haunts))
    };
    let first = play();
    assert!(first.0.contains("HauntStarted"));
    assert!(first.0.contains("HauntReemerged"));
    assert_eq!(first, play());
}
