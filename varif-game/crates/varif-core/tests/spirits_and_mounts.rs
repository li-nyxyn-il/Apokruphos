//! Spirits, rites and mounts (combat spec C7): weapons passing through
//! wraiths, resilience drain, spirit-bane items, rites and wards, kryptid
//! bodies, mounted units, thrown riders and dismounting, and how the world
//! opens and writes back such fights.

use std::collections::BTreeMap;
use varif_core::combat::{
    plan_side, strike_chance, to_hit, ActorKey, Cell, CombatEvent, Combatant, DamageKind, Fight,
    FightGrid, Mount, MountState, Order, Plan, PlanError, RangeBand, ReasonTag, Side, Standing,
    Struck, Weapon, WhiffReason, FOES, MOUNTED_PACE_BONUS, WARD_ROUNDS,
};
use varif_core::{
    load_world, mob, Animal, AnimalCondition, Command, CommandError, Event, MobId, PersonId,
    Spirit, TravelMode, World, HORSE,
};

mod common;
use common::FIRST_LEG;
use varif_core::calendar::Date;

const A: ActorKey = ActorKey(1);
const B: ActorKey = ActorKey(2);

const SWORD: Weapon = Weapon {
    min: 10,
    max: 20,
    reach: RangeBand::Engaged,
    kind: DamageKind::Cut,
    class: varif_core::combat::WeaponClass::Blade,
    hit: 0,
};

fn person(key: ActorKey, side: u8, x: i32) -> Combatant {
    let mut f = Combatant::new(key, Side(side), Cell::new(x, 4));
    f.weapon = SWORD;
    f
}

fn spirit(key: ActorKey, side: u8, x: i32, id: &str) -> Combatant {
    let def = mob(&MobId::new(id)).unwrap();
    Combatant::from_mob(key, Side(side), Cell::new(x, 4), def)
}

/// A person who knows the litany and nothing else about rites.
fn speaker(key: ActorKey, side: u8, x: i32) -> Combatant {
    with_litany(person(key, side, x))
}

fn with_litany(mut f: Combatant) -> Combatant {
    f.rites.litany = true;
    f
}

fn mounted(key: ActorKey, side: u8, x: i32) -> Combatant {
    let def = mob(&MobId::new(HORSE)).unwrap();
    let mut f = person(key, side, x);
    f.mount = Some(Mount::new(def, &AnimalCondition::fresh(def)));
    f
}

fn fight(seed: u64, fighters: Vec<Combatant>) -> Fight {
    Fight::new(0, seed, FightGrid::open(12, 9), fighters)
}

fn plans(list: &[(ActorKey, Plan)]) -> BTreeMap<ActorKey, Plan> {
    list.iter().cloned().collect()
}

fn strike(target: ActorKey) -> Order {
    Order::Attack {
        target,
        heavy: false,
    }
}

fn three_strikes(target: ActorKey) -> Plan {
    Plan::of([strike(target); 3])
}

// ---- wraiths -------------------------------------------------------------------

#[test]
fn an_ordinary_weapon_passes_through_a_wraith() {
    let mut f = fight(1, vec![person(A, 0, 3), spirit(B, 1, 4, "mahni")]);
    let before = f.fighter(B).unwrap().health;
    for _ in 0..3 {
        let events = f
            .resolve_round(&plans(&[
                (A, three_strikes(B)),
                (B, Plan::of([Order::Hold])),
            ]))
            .unwrap();
        let whiffs = events
            .iter()
            .filter(|e| {
                matches!(
                    e,
                    CombatEvent::StrikeWhiffed {
                        attacker: A,
                        reason: WhiffReason::PassedThrough,
                        ..
                    }
                )
            })
            .count();
        assert_eq!(whiffs, 3);
        assert!(!events
            .iter()
            .any(|e| matches!(e, CombatEvent::AttackResolved { attacker: A, .. })));
    }
    assert_eq!(f.fighter(B).unwrap().health, before);
}

#[test]
fn a_wraith_drains_resilience_and_not_health() {
    let mut f = fight(3, vec![person(A, 0, 3), spirit(B, 1, 4, "mahni")]);
    let mut drained = 0;
    for _ in 0..4 {
        let events = f
            .resolve_round(&plans(&[
                (A, Plan::of([Order::Hold])),
                (B, three_strikes(A)),
            ]))
            .unwrap();
        for e in &events {
            if let CombatEvent::AttackResolved {
                attacker: B,
                hit: true,
                damage,
                struck,
                ..
            } = e
            {
                assert_eq!(*struck, Struck::Resilience);
                drained += damage;
            }
        }
        assert!(!events
            .iter()
            .any(|e| matches!(e, CombatEvent::Wounded { .. })));
    }
    assert!(drained > 0, "four rounds of strikes should land some");
    let a = f.fighter(A).unwrap();
    assert_eq!(a.health, a.max_health, "health is untouched");
    assert_eq!(a.resilience, 100 - drained);
}

#[test]
fn zero_resilience_brings_a_fighter_down_without_a_wound() {
    let mut a = person(A, 0, 3);
    a.resilience = 1;
    let mut f = fight(5, vec![a, spirit(B, 1, 4, "mahni")]);
    let mut events = Vec::new();
    for _ in 0..6 {
        if f.outcome.is_some() {
            break;
        }
        events.extend(
            f.resolve_round(&plans(&[
                (A, Plan::of([Order::Hold])),
                (B, three_strikes(A)),
            ]))
            .unwrap(),
        );
    }
    let a = f.fighter(A).unwrap();
    assert_eq!(a.standing, Standing::Downed);
    assert_eq!(a.resilience, 0);
    assert!(a.health > 0);
    assert!(a.wounds.is_empty());
    assert!(events.contains(&CombatEvent::Downed { actor: A }));
}

#[test]
fn a_spirit_bane_blow_harms_a_wraith_and_banishes_it() {
    let mut a = person(A, 0, 3);
    a.spirit_bane = true;
    let mut b = spirit(B, 1, 4, "mahni");
    b.health = 1;
    let mut f = fight(7, vec![a, b]);
    let mut events = Vec::new();
    for _ in 0..10 {
        if f.outcome.is_some() {
            break;
        }
        events.extend(
            f.resolve_round(&plans(&[
                (A, three_strikes(B)),
                (B, Plan::of([Order::Hold])),
            ]))
            .unwrap(),
        );
    }
    let b = f.fighter(B).unwrap();
    assert_eq!(b.standing, Standing::Downed);
    assert!(b.banished);
    assert!(events.contains(&CombatEvent::Banished { actor: B }));
}

#[test]
fn a_kryptid_body_takes_ordinary_blows_and_is_not_banished_by_them() {
    let mut b = spirit(B, 1, 4, "whyndigo");
    assert_eq!(b.spirit, Some(Spirit::Daemon));
    b.health = 1;
    let mut f = fight(9, vec![person(A, 0, 3), b]);
    for _ in 0..10 {
        if f.outcome.is_some() {
            break;
        }
        f.resolve_round(&plans(&[
            (A, three_strikes(B)),
            (B, Plan::of([Order::Hold])),
        ]))
        .unwrap();
    }
    let b = f.fighter(B).unwrap();
    assert_eq!(b.standing, Standing::Downed);
    assert!(
        !b.banished,
        "an ordinary weapon slays the body, not the spirit"
    );
}

// ---- rites and wards -----------------------------------------------------------

/// What a rite does is in `rites.rs`; here, that it takes no health, does
/// nothing to flesh, does not carry past Near, and is surer with willpower.
#[test]
fn a_rite_harms_no_body_and_is_surer_with_willpower() {
    let (mut right, mut wrong) = (0, 0);
    for seed in 0..40 {
        let mut f = fight(seed, vec![speaker(A, 0, 2), spirit(B, 1, 4, "mahni")]);
        let events = f
            .resolve_round(&plans(&[
                (A, Plan::of([Order::Rite { target: B }])),
                (B, Plan::of([Order::Hold])),
            ]))
            .unwrap();
        assert!(events.contains(&CombatEvent::RiteStarted {
            actor: A,
            target: B,
            lands_on: 3
        }));
        let correct = events
            .iter()
            .find_map(|e| match e {
                CombatEvent::RiteResolved {
                    actor: A, correct, ..
                } => Some(*correct),
                _ => None,
            })
            .expect("a rite at Near lands");
        let b = f.fighter(B).unwrap();
        assert_eq!(b.health, b.max_health);
        assert_eq!(b.bound.is_some(), correct);
        if correct {
            right += 1;
        } else {
            wrong += 1;
        }
    }
    assert!(right > 0 && wrong > 0, "{right} right and {wrong} wrong");

    // A rite does nothing to flesh, spoken well or badly.
    for seed in 0..10 {
        let mut f = fight(seed, vec![speaker(A, 0, 2), person(B, 1, 4)]);
        f.resolve_round(&plans(&[(A, Plan::of([Order::Rite { target: B }]))]))
            .unwrap();
        let b = f.fighter(B).unwrap();
        assert_eq!((b.health, b.bound), (b.max_health, None));
    }
    // It does not carry past Near.
    let mut far = fight(2, vec![speaker(A, 0, 0), spirit(B, 1, 9, "mahni")]);
    let events = far
        .resolve_round(&plans(&[
            (A, Plan::of([Order::Rite { target: B }])),
            (B, Plan::of([Order::Hold])),
        ]))
        .unwrap();
    assert!(events.contains(&CombatEvent::StrikeWhiffed {
        attacker: A,
        target: B,
        reason: WhiffReason::OutOfReach
    }));
    // Willpower makes it surer.
    let ghost = spirit(B, 1, 4, "mahni");
    let mut weak = speaker(A, 0, 0);
    weak.fatigue = 20;
    weak.resilience = 20;
    let chance = |f: &Combatant| f.rite_odds(&ghost).unwrap().chance;
    assert_eq!((chance(&speaker(A, 0, 0)), chance(&weak)), (50, 42));
}

#[test]
fn a_ward_holds_for_two_rounds_and_only_spirits_feel_it() {
    let mut f = fight(4, vec![person(A, 0, 3), spirit(B, 1, 4, "mahni")]);
    let events = f
        .resolve_round(&plans(&[
            (A, Plan::of([Order::Ward])),
            (B, Plan::of([Order::Hold])),
        ]))
        .unwrap();
    assert!(events.contains(&CombatEvent::Warded {
        actor: A,
        rounds: WARD_ROUNDS
    }));
    let a = f.fighter(A).unwrap().clone();
    assert_eq!(a.ward, WARD_ROUNDS - 1, "one round of it is spent");
    let wraith = f.fighter(B).unwrap();
    assert!(strike_chance(wraith, &a, false) < to_hit(wraith, &a, false));
    let man = person(B, 1, 4);
    assert_eq!(strike_chance(&man, &a, false), to_hit(&man, &a, false));
    f.resolve_round(&plans(&[
        (A, Plan::of([Order::Hold])),
        (B, Plan::of([Order::Hold])),
    ]))
    .unwrap();
    assert_eq!(f.fighter(A).unwrap().ward, 0);
}

#[test]
fn a_called_name_wards_a_companion_beside_the_caller() {
    let call = |ally: Combatant| {
        let mut f = fight(4, vec![person(A, 0, 3), ally]);
        let plan = Plan::of([Order::CallName { target: B }]);
        let events = f.resolve_round(&plans(&[(A, plan)]));
        events.map(|events| (events, f))
    };
    let (events, f) = call(person(B, 0, 4)).unwrap();
    assert!(events.contains(&CombatEvent::NameCalled {
        actor: A,
        target: B,
        rounds: WARD_ROUNDS
    }));
    let ward = |f: &Fight, key| f.fighter(key).unwrap().ward;
    assert_eq!((ward(&f, A), ward(&f, B)), (0, WARD_ROUNDS - 1));

    // Too far off, or down, nobody answers.
    let mut down = person(B, 0, 4);
    down.standing = Standing::Downed;
    down.health = 0;
    for ally in [person(B, 0, 9), down] {
        let (events, f) = call(ally).unwrap();
        assert!(events.contains(&CombatEvent::NameUnanswered {
            actor: A,
            target: B
        }));
        assert_eq!(ward(&f, B), 0);
    }

    // A foe's name is not called.
    let refused = call(person(B, 1, 4)).unwrap_err();
    assert_eq!(
        refused,
        PlanError::NotAnAlly {
            actor: A,
            target: B
        }
    );
}

// ---- mounts --------------------------------------------------------------------

#[test]
fn hits_on_a_mounted_unit_land_on_rider_or_horse() {
    let (mut on_rider, mut on_horse) = (0, 0);
    for seed in 0..30 {
        let mut f = fight(seed, vec![mounted(A, 0, 3), person(B, 1, 4)]);
        let events = f
            .resolve_round(&plans(&[
                (A, Plan::of([Order::Hold])),
                (B, three_strikes(A)),
            ]))
            .unwrap();
        for e in &events {
            if let CombatEvent::AttackResolved {
                hit: true, struck, ..
            } = e
            {
                match struck {
                    Struck::Health => on_rider += 1,
                    Struck::MountHealth => on_horse += 1,
                    other => panic!("an ordinary blow struck {other:?}"),
                }
            }
        }
        let a = f.fighter(A).unwrap();
        let horse = a.mount.as_ref().unwrap();
        assert!(horse.health <= horse.max_health);
    }
    assert!(on_rider > 0 && on_horse > 0, "{on_rider} and {on_horse}");
}

#[test]
fn a_horse_killed_under_its_rider_throws_them_and_drops_their_orders() {
    // Find a seed where the first landing hit goes to the horse.
    for seed in 0..60 {
        let mut a = mounted(A, 0, 3);
        a.mount.as_mut().unwrap().health = 1;
        let mut f = fight(seed, vec![a, person(B, 1, 4)]);
        let walk = Order::MoveToTile {
            cell: Cell::new(0, 0),
        };
        // A holds two sub-steps, then walks off; B strikes at once.
        let events = f
            .resolve_round(&plans(&[
                (A, Plan::of([Order::Hold, Order::Hold, walk])),
                (B, Plan::of([strike(A)])),
            ]))
            .unwrap();
        if !events.contains(&CombatEvent::MountKilled { rider: A }) {
            continue;
        }
        let a = f.fighter(A).unwrap();
        assert!(a.is_up());
        assert_eq!(a.mount.as_ref().unwrap().state, MountState::Killed);
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, CombatEvent::Moved { actor: A, .. })),
            "a thrown rider's orders drop"
        );
        assert_eq!(a.speed(), person(B, 0, 0).speed(), "on foot now");
        return;
    }
    panic!("no seed put the first hit on the horse");
}

#[test]
fn a_downed_rider_s_horse_bolts() {
    for seed in 0..60 {
        let mut a = mounted(A, 0, 3);
        a.health = 1;
        let mut f = fight(seed, vec![a, person(B, 1, 4)]);
        let events = f
            .resolve_round(&plans(&[
                (A, Plan::of([Order::Hold])),
                (B, three_strikes(A)),
            ]))
            .unwrap();
        if !events.contains(&CombatEvent::Downed { actor: A }) {
            continue;
        }
        assert!(events.contains(&CombatEvent::MountBolted { rider: A }));
        let mount = f.fighter(A).unwrap().mount.as_ref().unwrap();
        assert_eq!(mount.state, MountState::Bolted);
        return;
    }
    panic!("no seed downed the rider");
}

/// A mounted unit moves at the horse's pace and holds its cell as a horse;
/// dismounting leads the horse off and needs a horse.
#[test]
fn dismounting_leads_the_horse_off_and_needs_a_horse() {
    let rider = mounted(A, 0, 0);
    let horse = mob(&MobId::new(HORSE)).unwrap();
    assert_eq!(rider.speed(), horse.combat_speed + MOUNTED_PACE_BONUS);
    assert_eq!(rider.bulk(), horse.size);
    assert!(rider.speed() > person(B, 0, 0).speed());

    let mut f = fight(1, vec![mounted(A, 0, 3), person(B, 1, 9)]);
    let events = f
        .resolve_round(&plans(&[(A, Plan::of([Order::Dismount]))]))
        .unwrap();
    assert!(events.contains(&CombatEvent::Dismounted { actor: A }));
    let a = f.fighter(A).unwrap();
    assert_eq!(a.mount.as_ref().unwrap().state, MountState::Dismounted);
    assert_eq!(a.bulk(), 1);
    assert_eq!(
        f.resolve_round(&plans(&[(A, Plan::of([Order::Dismount]))])),
        Err(PlanError::NotMounted(A))
    );
}

#[test]
fn the_same_seed_gives_the_same_spirit_and_mount_fight() {
    let run = || {
        let mut f = fight(
            11,
            vec![with_litany(mounted(A, 0, 3)), spirit(B, 1, 5, "mahni"), {
                let mut c = person(ActorKey(3), 0, 2);
                c.spirit_bane = true;
                c
            }],
        );
        let mut log = Vec::new();
        for _ in 0..5 {
            if f.outcome.is_some() {
                break;
            }
            let mut all = plan_side(&f, FOES).orders();
            all.insert(A, Plan::of([Order::Ward, Order::Rite { target: B }]));
            all.insert(ActorKey(3), three_strikes(B));
            log.push(f.resolve_round(&all).unwrap());
        }
        (f, log)
    };
    assert_eq!(run(), run());
}

// ---- in the world --------------------------------------------------------------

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

#[test]
fn spirits_are_not_hunted_and_the_horse_is_never_a_foe() {
    let mut world = world();
    assert_eq!(
        world.apply(Command::Hunt {
            mob: MobId::new("mahni"),
            count: None,
        }),
        Err(CommandError::NotHuntable(MobId::new("mahni")))
    );
    assert_eq!(
        world.apply(Command::MeetMobs {
            mob: MobId::new(HORSE),
            count: 1
        }),
        Err(CommandError::NeverAFoe(MobId::new(HORSE)))
    );
}

/// Wraiths withdraw in daylight and come on at night. The sun sets their
/// daylight (Pixel Vista roadmap step 58): with a fixed date at the slice's
/// latitude (45° north), the same hour is light in summer and dark in winter.
#[test]
fn wraiths_keep_the_suns_hours_not_the_clocks() {
    let at = |month: u32, hour: u32, minute: u32| {
        let mut world = world();
        world.date = Date::new(192, month, 1).unwrap();
        world.hour = hour;
        world.minute = minute;
        world
    };
    // The summer solstice, 1 Aetyr: light from about 4:12 to 19:49.
    assert!(at(5, 19, 30).is_daylight());
    assert!(at(5, 5, 0).is_daylight());
    assert!(!at(5, 20, 0).is_daylight());
    // The winter solstice, 1 Jhuze: light from about 7:38 to 16:23.
    assert!(!at(1, 17, 0).is_daylight());
    assert!(!at(1, 7, 0).is_daylight());
    assert!(at(1, 8, 0).is_daylight());

    // A summer evening fight: the wraiths withdraw and leave the field.
    let mut world = at(5, 19, 30);
    meet(&mut world, "mahni", 2);
    let mut events = Vec::new();
    for _ in 0..20 {
        if world.fight.is_none() {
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
    assert!(world.fight.is_none());
    assert!(!events
        .iter()
        .any(|e| matches!(e, Event::SpiritBanished { .. } | Event::FatesDue { .. })));

    // The same hour in winter is night: they come on.
    let mut world = at(1, 19, 30);
    meet(&mut world, "mahni", 2);
    world
        .apply(Command::SubmitPlans {
            plans: BTreeMap::new(),
        })
        .unwrap();
    let active = world.fight.as_mut().expect("the fight goes on at night");
    assert!(!active.fight.ai.daylight);
    // At night the wraiths come on; in daylight they all plan to withdraw.
    let planned = plan_side(&active.fight, FOES);
    assert!(planned
        .reasons()
        .values()
        .all(|r| *r != ReasonTag::Withdraw));
    active.fight.ai.daylight = true;
    let planned = plan_side(&active.fight, FOES);
    assert!(planned
        .reasons()
        .values()
        .all(|r| *r == ReasonTag::Withdraw));
}

#[test]
fn a_party_that_cannot_harm_wraiths_is_drained_but_not_wounded() {
    let mut world = world();
    world.hour = 23;
    let player = world.player_id().unwrap();
    let before = world.person(player).unwrap().sheet.clone().unwrap();
    meet(&mut world, "mahni", 3);
    let events = world.apply(Command::AutoResolve).unwrap();
    assert!(world.fight.is_none(), "auto-resolve ends the fight");
    let after = world.person(player).unwrap().sheet.clone().unwrap();
    assert!(after.resilience < before.resilience);
    assert!(after.resilience >= 1);
    assert_eq!(after.health, before.health, "wraiths take no health");
    assert_eq!(after.wounds, before.wounds);
    // The party is drained down, or breaks and runs (party fighters may
    // break in auto-resolve, Decided 9 Dec 2026); either way the wraiths
    // are not beaten by weapons.
    assert!(events.iter().any(|e| matches!(e, Event::FightEnded { .. })));
    assert!(!events
        .iter()
        .any(|e| matches!(e, Event::SpiritBanished { .. } | Event::FatesDue { .. })));
}

#[test]
fn a_banished_spirit_needs_no_fate() {
    let mut world = world();
    world.hour = 23;
    meet(&mut world, "mahni", 1);
    let active = world.fight.as_mut().unwrap();
    let key = *active.mobs.keys().next().unwrap();
    let f = active.fight.fighters.get_mut(&key).unwrap();
    f.health = 0;
    f.standing = Standing::Downed;
    f.banished = true;
    let events = world
        .apply(Command::SubmitPlans {
            plans: BTreeMap::new(),
        })
        .unwrap();
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::SpiritBanished { mob, .. } if mob.as_str() == "mahni")));
    assert!(!events.iter().any(|e| matches!(e, Event::FatesDue { .. })));
    assert!(world.fight.is_none());
}

#[test]
fn slaying_a_kryptid_body_leaves_no_carcass() {
    let mut world = world();
    meet(&mut world, "whyndigo", 1);
    let active = world.fight.as_mut().unwrap();
    let key = *active.mobs.keys().next().unwrap();
    let f = active.fight.fighters.get_mut(&key).unwrap();
    f.health = 0;
    f.standing = Standing::Downed;
    let events = world
        .apply(Command::SubmitPlans {
            plans: BTreeMap::new(),
        })
        .unwrap();
    assert!(events.contains(&Event::FatesDue {
        fighters: vec![key]
    }));
    let events = world
        .apply(Command::ChooseFate {
            fighter: key,
            fate: varif_core::combat::Fate::Kill,
        })
        .unwrap();
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::KryptidBodySlain { mob, .. } if mob.as_str() == "whyndigo")));
    assert!(world.carcasses.is_empty());
}

/// Gives `owner` a fresh horse called `name`.
fn give_horse(world: &mut World, owner: PersonId, name: &str) {
    let id = MobId::new(HORSE);
    let condition = AnimalCondition::fresh(mob(&id).unwrap());
    world.animals.push(Animal {
        name: name.to_string(),
        mob: id,
        owner,
        condition,
    });
}

/// The player's party on horseback, met by two wolves, and the player's key
/// in the fight.
fn ride_into_wolves(world: &mut World) -> ActorKey {
    // By the dev menu's rule: not everyone here has a horse.
    let ride = varif_core::DebugCommand::SetTravelMode {
        mode: TravelMode::Horse,
    };
    world.apply(Command::Debug(ride)).unwrap();
    let player = world.player_id().unwrap();
    meet(world, "wolf", 2);
    let people = &world.fight.as_ref().unwrap().people;
    *people.iter().find(|(_, id)| **id == player).unwrap().0
}

/// Fells the wolves and leaves them, with the player's horse changed by
/// `hurt` first.
fn beat_the_wolves(world: &mut World, rider: ActorKey, hurt: fn(&mut Mount)) -> Vec<Event> {
    let active = world.fight.as_mut().unwrap();
    let me = active.fight.fighters.get_mut(&rider).unwrap();
    hurt(me.mount.as_mut().unwrap());
    let wolves: Vec<ActorKey> = active.mobs.keys().copied().collect();
    for key in &wolves {
        let f = active.fight.fighters.get_mut(key).unwrap();
        f.health = 0;
        f.standing = Standing::Downed;
    }
    let plans = BTreeMap::new();
    let mut events = world.apply(Command::SubmitPlans { plans }).unwrap();
    for fighter in wolves {
        let fate = varif_core::combat::Fate::Leave;
        events.extend(world.apply(Command::ChooseFate { fighter, fate }).unwrap());
    }
    assert!(world.fight.is_none());
    events
}

fn on_horseback(world: &World, key: ActorKey) -> bool {
    let fight = &world.fight.as_ref().unwrap().fight;
    fight.fighter(key).unwrap().ridden().is_some()
}

/// Riding gives nobody a horse: until stables sell them the party may still
/// travel on horseback, but someone who owns none fights on foot.
#[test]
fn a_party_with_no_horses_rides_but_fights_on_foot() {
    let mut world = world();
    let rider = ride_into_wolves(&mut world);
    assert_eq!(world.travel_mode, TravelMode::Horse);
    assert!(!on_horseback(&world, rider));
    assert!(world.animals.is_empty());
}

/// A wounded horse is the same horse after the fight, and mends with days.
#[test]
fn a_wounded_horse_is_the_same_after_the_fight_and_heals() {
    let mut world = world();
    let player = world.player_id().unwrap();
    give_horse(&mut world, player, "Ash");
    give_horse(&mut world, player, "Bramble");
    let rider = ride_into_wolves(&mut world);
    assert!(on_horseback(&world, rider));
    beat_the_wolves(&mut world, rider, |mount| {
        mount.health = 30;
        mount.wounds.push(varif_core::combat::Severity::Light);
    });
    let [ash, bramble] = &world.animals[..] else {
        panic!("{:?}", world.animals)
    };
    assert_eq!((ash.name.as_str(), ash.condition.health), ("Ash", 30));
    assert_eq!(ash.condition.wounds.len(), 1);
    assert_eq!(bramble.condition.health, 120, "nobody rode Bramble");

    let rider = ride_into_wolves(&mut world);
    let fight = &world.fight.as_ref().unwrap().fight;
    let mount = fight.fighter(rider).unwrap().mount.as_ref().unwrap();
    assert_eq!(mount.health, 30);
    beat_the_wolves(&mut world, rider, |_| {});
    for _ in 0..2 {
        world.apply(Command::Wait { hours: 24 }).unwrap();
    }
    let after = world.animals[0].condition.health;
    assert_eq!(after, 30 + 2 * 12);
    for _ in 0..40 {
        world.apply(Command::Wait { hours: 24 }).unwrap();
    }
    let ash = &world.animals[0].condition;
    assert_eq!((ash.health, ash.wounds.len()), (120, 0));
}

#[test]
fn a_killed_horse_stays_dead_and_its_owner_goes_on_foot() {
    let mut world = world();
    let player = world.player_id().unwrap();
    give_horse(&mut world, player, "Ash");
    let rider = ride_into_wolves(&mut world);
    let events = beat_the_wolves(&mut world, rider, |mount| {
        mount.state = MountState::Killed;
    });
    assert!(events.contains(&Event::HorseKilled {
        rider: player,
        name: "Ash".into()
    }));
    assert!(events.contains(&Event::TravelModeChanged {
        mode: TravelMode::OnFoot
    }));
    assert_eq!(world.travel_mode, TravelMode::OnFoot);
    world.apply(Command::Wait { hours: 24 }).unwrap();
    assert!(world.animals[0].condition.dead);
    assert_eq!(world.animals[0].condition.health, 0);

    let rider = ride_into_wolves(&mut world);
    assert!(!on_horseback(&world, rider));
}

/// `world` as a save from before animals had owners, with `horses` as such
/// a save held them.
fn old_save(world: &World, horses: &str) -> World {
    // Written on Windows, a save's lines end in "\r\n".
    let text = world.to_ron().unwrap().replace("\r\n", "\n");
    let owned = "    animals_owned: true,\n";
    assert!(text.contains(owned));
    World::from_ron(&text.replace(owned, horses)).unwrap()
}

/// A party saved riding is given its horses once: those that had fought as
/// they were, a dead one still dead, and a fresh one to everybody else.
#[test]
fn an_old_save_is_given_its_horses_once() {
    let mut world = world();
    let friend = PersonId(
        world
            .people
            .iter()
            .position(|p| !p.is_player() && p.sheet.is_some())
            .unwrap() as u32,
    );
    world.people[friend.index()].in_party = true;
    let player = world.player_id().unwrap();
    let on_foot = old_save(&world, "");
    assert!(on_foot.animals.is_empty());

    world.travel_mode = TravelMode::Horse;
    let fought = format!(
        "    horses: {{ ({}): (health: 40, fatigue: 90, resilience: 80) }},\n",
        player.0
    );
    let loaded = old_save(&world, &fought);
    assert_eq!(loaded.travel_mode, TravelMode::Horse);
    let health = |world: &World, owner| -> Vec<u32> {
        world
            .animals
            .iter()
            .filter(|a| a.owner == owner)
            .map(|a| a.condition.health)
            .collect()
    };
    assert_eq!(health(&loaded, player), [40]);
    assert_eq!(health(&loaded, friend), [120]);
    assert_ne!(loaded.animals[0].name, loaded.animals[1].name);

    // Once: the same party with its horses gone is given no more.
    let mut again = loaded.clone();
    assert_eq!(World::from_ron(&again.to_ron().unwrap()).unwrap(), loaded);
    again.animals.clear();
    let again = World::from_ron(&again.to_ron().unwrap()).unwrap();
    assert!(again.animals.is_empty());

    let dead = fought.replace("resilience: 80", "resilience: 80, dead: true");
    let loaded = old_save(&world, &dead);
    let own = |a: &&Animal| a.owner == player;
    assert!(loaded.animals.iter().find(own).unwrap().condition.dead);
    assert_eq!(loaded.animals.iter().filter(own).count(), 1);
}
