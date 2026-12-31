//! Animals in fights (combat spec C5, Fauna Mob6): the species files,
//! hunting, animals met on the road, animal fates, carcasses and offences.

use std::collections::BTreeMap;
use varif_core::combat::{
    plan_side, ActorKey, AiProfile, Archetype, Cell, CombatEvent, Combatant, Fate, Fight,
    FightCause, FightGrid, Outcome, ReasonTag, Side, Standing, Struck, Weapon, FOES,
};
use varif_core::{
    load_world, mob, mobs, Command, CommandError, Event, MobId, Offend, Patron, Temperament, World,
    MINUTES_PER_HOUR,
};

mod common;
use common::FIRST_LEG;

fn world() -> World {
    load_world(FIRST_LEG).expect("the first leg data should load")
}

fn animals(world: &World) -> Vec<ActorKey> {
    let active = world.fight.as_ref().expect("a fight is on");
    active.mobs.keys().copied().collect()
}

/// Knocks every animal of the fight down, as if the party had won.
fn down_every_animal(world: &mut World) {
    let active = world.fight.as_mut().unwrap();
    let keys: Vec<ActorKey> = active.mobs.keys().copied().collect();
    for key in keys {
        let f = active.fight.fighters.get_mut(&key).unwrap();
        f.health = 0;
        f.standing = Standing::Downed;
    }
}

/// Plays rounds with the party holding until the fight ends or a fate is
/// due.
fn play_out(world: &mut World) -> Vec<Event> {
    let mut events = Vec::new();
    for _ in 0..50 {
        let Some(active) = world.fight.as_ref() else {
            break;
        };
        if active.fight.outcome.is_some() {
            break;
        }
        events.extend(
            world
                .apply(Command::SubmitPlans {
                    plans: BTreeMap::new(),
                })
                .unwrap(),
        );
    }
    events
}

// ---- the species files ---------------------------------------------------------

#[test]
fn the_species_files_load_and_a_fighter_takes_its_numbers_from_them() {
    let wolf = mob(&MobId::new("wolf")).expect("the wolf is defined");
    assert_eq!(wolf.temperament, Temperament::Hunting);
    assert!(wolf.group.0 >= 2, "wolves come in packs");
    assert!(wolf.hostile);
    assert!(wolf.health > 0);
    for def in mobs().values() {
        assert_eq!(def.problem(), None, "{}", def.id);
    }

    // An animal fighter takes its numbers from its species.
    let f = Combatant::from_mob(ActorKey::mob(1), FOES, Cell::new(1, 1), wolf);
    assert_eq!(f.max_health, wolf.health);
    assert_eq!((f.weapon.min, f.weapon.max), wolf.damage);
    assert_eq!(f.speed(), wolf.combat_speed, "a fixed pace, not vitality");
}

// ---- hunting -------------------------------------------------------------------

/// A hunt opens a fight the party started against unaware animals; hunted
/// deer run once they notice; an unknown species is not hunted.
#[test]
fn a_hunt_opens_a_fight_against_unaware_animals_that_run_once_they_notice() {
    let mut world = world();
    assert_eq!(
        world.apply(Command::Hunt {
            mob: MobId::new("dragon"),
            count: None,
        }),
        Err(CommandError::UnknownMob(MobId::new("dragon")))
    );
    let events = world
        .apply(Command::Hunt {
            mob: MobId::new("deer"),
            count: None,
        })
        .unwrap();
    assert!(matches!(
        &events[0],
        Event::FightBegan { cause: FightCause::Hunt { mob }, .. } if mob.as_str() == "deer"
    ));
    assert_eq!(
        FightCause::Hunt {
            mob: MobId::new("deer")
        }
        .opened_by(),
        Side::PARTY
    );
    let active = world.fight.as_ref().unwrap();
    let deer = mob(&MobId::new("deer")).unwrap();
    let count = active.mobs.len() as u8;
    assert!((deer.group.0..=deer.group.1).contains(&count));

    // The first round they have not noticed the party.
    let events = world
        .apply(Command::SubmitPlans {
            plans: BTreeMap::new(),
        })
        .unwrap();
    let Some(Event::FightRound { reasons, .. }) = events
        .iter()
        .find(|e| matches!(e, Event::FightRound { .. }))
    else {
        panic!("a round was played");
    };
    assert!(reasons.values().all(|r| *r == ReasonTag::Unaware));
    let events = play_out(&mut world);
    let fled = events
        .iter()
        .filter_map(|e| match e {
            Event::FightRound { events, .. } => Some(events),
            _ => None,
        })
        .flatten()
        .filter(|e| matches!(e, CombatEvent::Fled { .. }))
        .count();
    assert!(fled > 0, "left alone, the deer get away");
    assert!(world.fight.is_none());
    assert!(events.iter().any(|e| matches!(
        e,
        Event::FightEnded {
            outcome: Outcome::Won(Side::PARTY),
            ..
        }
    )));
}

#[test]
fn an_avoider_turns_on_the_one_who_hurt_it() {
    let a = ActorKey::mob(1);
    let p = ActorKey(77);
    let grid = FightGrid::open(10, 5);
    let before = Fight::new(
        1,
        9,
        grid,
        [
            Combatant::new(p, Side::PARTY, Cell::new(1, 2)),
            Combatant::new(a, FOES, Cell::new(2, 2)),
        ],
    );
    let mut fight = before.clone();
    fight
        .ai
        .profiles
        .insert(a, AiProfile::new(Archetype::Avoider, 50, Cell::new(2, 2)));
    let planned = plan_side(&fight, FOES);
    assert!(planned.broke.contains(&a), "it means to get away");
    fight.ai.apply(&planned);
    let mut after = fight.clone();
    after.fighters.get_mut(&a).unwrap().health -= 10;
    let events = [CombatEvent::AttackResolved {
        attacker: p,
        target: a,
        hit: true,
        damage: 10,
        struck: Struck::Health,
        contact: Default::default(),
    }];
    let mut ai = fight.ai.clone();
    ai.observe(&fight, &after, &events);
    assert_eq!(ai.profiles[&a].archetype, Archetype::Provoked);
    assert!(!ai.broken.contains(&a), "hurt, it stops running");
}

#[test]
fn an_anchor_never_breaks() {
    let a = ActorKey::mob(1);
    let mut fight = Fight::new(
        1,
        9,
        FightGrid::open(10, 5),
        [
            Combatant::new(ActorKey(70), Side::PARTY, Cell::new(1, 1)),
            Combatant::new(ActorKey(71), Side::PARTY, Cell::new(1, 3)),
            Combatant::new(ActorKey(72), Side::PARTY, Cell::new(1, 4)),
            Combatant::new(a, FOES, Cell::new(6, 2)),
        ],
    );
    fight
        .ai
        .profiles
        .insert(a, AiProfile::new(Archetype::Anchor, 0, Cell::new(6, 2)));
    fight.fighters.get_mut(&a).unwrap().health = 5;
    let planned = plan_side(&fight, FOES);
    assert!(planned.broke.is_empty());
}

// ---- fates, carcasses and offences --------------------------------------------

#[test]
fn a_beaten_animal_is_killed_for_its_carcass_or_left() {
    let mut world = world();
    world
        .apply(Command::Hunt {
            mob: MobId::new("deer"),
            count: None,
        })
        .unwrap();
    down_every_animal(&mut world);
    let events = world
        .apply(Command::SubmitPlans {
            plans: BTreeMap::new(),
        })
        .unwrap();
    let Some(Event::FatesDue { fighters }) =
        events.iter().find(|e| matches!(e, Event::FatesDue { .. }))
    else {
        panic!("the beaten deer wait for the player's choice");
    };
    let fighters = fighters.clone();
    assert_eq!(fighters.len(), animals(&world).len());
    let first = fighters[0];
    assert_eq!(
        world.apply(Command::ChooseFate {
            fighter: first,
            fate: Fate::Rob
        }),
        Err(CommandError::FateNotForAnimals(Fate::Rob))
    );
    let events = world
        .apply(Command::ChooseFate {
            fighter: first,
            fate: Fate::Kill,
        })
        .unwrap();
    assert!(events.iter().any(|e| matches!(
        e,
        Event::MobKilled { mob, fighter, .. } if mob.as_str() == "deer" && *fighter == first
    )));
    assert!(
        !events.iter().any(|e| matches!(e, Event::Offence { .. })),
        "deer have no patron"
    );
    assert_eq!(world.carcasses.len(), 1);
    assert_eq!(world.carcasses[0].place, world.party_at);
    for fighter in &fighters[1..] {
        let events = world
            .apply(Command::ChooseFate {
                fighter: *fighter,
                fate: Fate::Leave,
            })
            .unwrap();
        assert!(events.iter().any(|e| matches!(e, Event::MobSpared { .. })));
    }
    assert!(world.fight.is_none(), "the last fate ends the fight");
}

#[test]
fn a_carcass_spoils_on_the_game_clock() {
    let mut world = world();
    world
        .apply(Command::Hunt {
            mob: MobId::new("jackalope"),
            count: None,
        })
        .unwrap();
    down_every_animal(&mut world);
    let events = world
        .apply(Command::SubmitPlans {
            plans: BTreeMap::new(),
        })
        .unwrap();
    let Some(Event::FatesDue { fighters }) =
        events.iter().find(|e| matches!(e, Event::FatesDue { .. }))
    else {
        panic!("fates are due");
    };
    for fighter in fighters.clone() {
        world
            .apply(Command::ChooseFate {
                fighter,
                fate: Fate::Kill,
            })
            .unwrap();
    }
    let spoil = mob(&MobId::new("jackalope")).unwrap().spoil_hours;
    let carcasses = world.carcasses.len();
    assert!(carcasses > 0);
    let early = world
        .advance(spoil * MINUTES_PER_HOUR - 2, varif_core::AdvanceKind::Spend)
        .events;
    assert!(!early
        .iter()
        .any(|e| matches!(e, Event::CarcassSpoiled { .. })));
    assert_eq!(world.carcasses.len(), carcasses);
    let late = world.advance(2, varif_core::AdvanceKind::Spend).events;
    let spoiled = late
        .iter()
        .filter(|e| matches!(e, Event::CarcassSpoiled { .. }))
        .count();
    assert_eq!(spoiled, carcasses);
    assert!(world.carcasses.is_empty());
}

#[test]
fn killing_a_protected_animal_offends_its_patron() {
    let mut world = world();
    world
        .apply(Command::Hunt {
            mob: MobId::new("red_falcon"),
            count: None,
        })
        .unwrap();
    down_every_animal(&mut world);
    world
        .apply(Command::SubmitPlans {
            plans: BTreeMap::new(),
        })
        .unwrap();
    let falcon = animals(&world)[0];
    let events = world
        .apply(Command::ChooseFate {
            fighter: falcon,
            fate: Fate::Kill,
        })
        .unwrap();
    let offence = events
        .iter()
        .find_map(|e| match e {
            Event::Offence {
                patron,
                trigger,
                by,
                ..
            } => Some((patron.clone(), *trigger, *by)),
            _ => None,
        })
        .expect("Phionyx is offended");
    assert_eq!(offence.0, Patron::God("Phionyx".to_string()));
    assert_eq!(offence.1, Offend::Kill);
    assert_eq!(offence.2, world.player_id());
}

// ---- animals that come at the party -------------------------------------------

#[test]
fn wolves_that_beat_the_party_leave_the_player_alive() {
    let mut world = world();
    let events = world
        .apply(Command::MeetMobs {
            mob: MobId::new("wolf"),
            count: 5,
        })
        .unwrap();
    assert!(matches!(
        &events[0],
        Event::FightBegan {
            cause: FightCause::Encounter { .. },
            ..
        }
    ));
    let active = world.fight.as_ref().unwrap();
    assert_eq!(active.mobs.len(), 5);
    // The party is too weak to win.
    for key in active.people.keys().copied().collect::<Vec<_>>() {
        let f = world
            .fight
            .as_mut()
            .unwrap()
            .fight
            .fighters
            .get_mut(&key)
            .unwrap();
        f.health = 1;
        f.weapon = Weapon::FISTS;
    }
    let events = play_out(&mut world);
    assert!(world.fight.is_none());
    assert!(events.iter().any(|e| matches!(
        e,
        Event::FightEnded {
            outcome: Outcome::Won(FOES),
            ..
        }
    )));
    let player = world.player_id().unwrap();
    assert!(
        !world.people[player.index()].dead,
        "wolves leave the player"
    );
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::Spared { person, by: None } if *person == player)));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, Event::CrimeRecorded { .. })),
        "animals commit no crimes"
    );
}

#[test]
fn a_pack_has_a_leader_and_a_group_beyond_one_column_fits_the_field() {
    let mut world = world();
    world
        .apply(Command::MeetMobs {
            mob: MobId::new("bison"),
            count: 8,
        })
        .unwrap();
    let active = world.fight.as_ref().unwrap();
    let fight = &active.fight;
    let mut cells = std::collections::BTreeSet::new();
    for key in active.mobs.keys() {
        let f = fight.fighter(*key).unwrap();
        assert!(fight.grid.walkable(f.cell), "{:?} is on the field", f.cell);
        assert!(cells.insert(f.cell), "one animal to a cell");
    }
    assert!(fight.ai.leader_of(fight, FOES).is_some());
}

/// Travels an hour toward the falls on a road where an encounter is
/// certain, `days` after the start.
fn meet_on_the_road(days: u32) -> (World, Vec<Event>) {
    let mut world = world();
    let here = world.party_at;
    let falls = world.find_place("falls").unwrap();
    for road in &mut world.roads {
        if road.joins(here, falls) {
            road.encounter_chance = 100;
        }
    }
    world.date = world.date.plus_days(days);
    let events = world
        .apply(Command::Travel {
            to: falls,
            time: varif_core::GameMinutes::from_hours(1),
        })
        .unwrap();
    (world, events)
}

fn met(events: &[Event]) -> Option<(MobId, u8, bool)> {
    events.iter().find_map(|e| match e {
        Event::MobsMet {
            mob,
            count,
            hostile,
        } => Some((mob.clone(), *count, *hostile)),
        _ => None,
    })
}

#[test]
fn a_road_encounter_meets_animals_and_hostile_ones_attack() {
    let mut hostile_seen = false;
    let mut calm_seen = false;
    for days in 0..40 {
        let (world, events) = meet_on_the_road(days);
        // Some days it is robbers (`tests/robbers.rs`).
        if world.is_held_up() {
            assert_eq!(met(&events), None);
            continue;
        }
        let (species, count, hostile) = met(&events).expect("every road encounter meets something");
        let def = mob(&species).unwrap();
        assert!((def.group.0..=def.group.1).contains(&count));
        assert_eq!(hostile, def.hostile);
        assert_eq!(world.fight.is_some(), hostile);
        if hostile {
            assert_eq!(world.fight.as_ref().unwrap().mobs.len(), usize::from(count));
            hostile_seen = true;
        } else {
            calm_seen = true;
        }
        // The same day and road meet the same again: drawn from the game
        // seed, not the running stream.
        let (_, again) = meet_on_the_road(days);
        assert_eq!(met(&again), met(&events));
    }
    assert!(hostile_seen && calm_seen, "forty days meet both kinds");
}
