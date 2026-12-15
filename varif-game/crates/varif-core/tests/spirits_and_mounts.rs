//! Spirits, rites and mounts (combat spec C7): weapons passing through
//! wraiths, resilience drain, spirit-bane items, rites and wards, kryptid
//! bodies, mounted units, thrown riders and dismounting, and how the world
//! opens and writes back such fights.

use std::collections::BTreeMap;
use varif_core::combat::{
    plan_side, rite_chance, strike_chance, to_hit, ActorKey, Cell, CombatEvent, Combatant,
    DamageKind, Fight, FightGrid, Mount, MountState, Order, Plan, PlanError, RangeBand, ReasonTag,
    Side, Standing, Struck, Weapon, WhiffReason, FOES, MOUNTED_PACE_BONUS, RITE_DAMAGE,
    WARD_ROUNDS,
};
use varif_core::{
    load_world, mob, Command, CommandError, Event, Horse, MobId, Spirit, TravelMode, World, HORSE,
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

fn mounted(key: ActorKey, side: u8, x: i32) -> Combatant {
    let def = mob(&MobId::new(HORSE)).unwrap();
    let mut f = person(key, side, x);
    f.mount = Some(Mount::new(def, &Horse::fresh(def)));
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

#[test]
fn a_rite_harms_a_spirit_only_when_performed_correctly() {
    let (mut right, mut wrong) = (0, 0);
    for seed in 0..40 {
        let mut f = fight(seed, vec![person(A, 0, 2), spirit(B, 1, 4, "mahni")]);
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
        let (correct, damage) = events
            .iter()
            .find_map(|e| match e {
                CombatEvent::RiteResolved {
                    actor: A,
                    correct,
                    damage,
                    ..
                } => Some((*correct, *damage)),
                _ => None,
            })
            .expect("a rite at Near lands");
        let b = f.fighter(B).unwrap();
        if correct {
            right += 1;
            assert!((RITE_DAMAGE.0..=RITE_DAMAGE.1).contains(&damage));
            assert_eq!(b.health, b.max_health - damage);
        } else {
            wrong += 1;
            assert_eq!(damage, 0);
            assert_eq!(b.health, b.max_health);
        }
    }
    assert!(right > 0 && wrong > 0, "{right} right and {wrong} wrong");
}

#[test]
fn a_rite_does_nothing_to_flesh_and_does_not_carry_past_near() {
    let mut f = fight(2, vec![person(A, 0, 2), person(B, 1, 4)]);
    let events = f
        .resolve_round(&plans(&[(A, Plan::of([Order::Rite { target: B }]))]))
        .unwrap();
    assert!(events.iter().any(|e| matches!(
        e,
        CombatEvent::RiteResolved {
            actor: A,
            damage: 0,
            ..
        }
    )));
    let mut far = fight(2, vec![person(A, 0, 0), spirit(B, 1, 9, "mahni")]);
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
}

#[test]
fn willpower_and_level_make_rites_surer() {
    let mut weak = person(A, 0, 0);
    weak.fatigue = 20;
    weak.resilience = 20;
    let mut strong = person(A, 0, 0);
    strong.level = 5;
    assert!(rite_chance(&strong) > rite_chance(&weak));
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

// ---- mounts --------------------------------------------------------------------

#[test]
fn a_mounted_unit_moves_at_the_horse_pace_and_holds_its_cell_as_a_horse() {
    let rider = mounted(A, 0, 0);
    let horse = mob(&MobId::new(HORSE)).unwrap();
    assert_eq!(rider.speed(), horse.combat_speed + MOUNTED_PACE_BONUS);
    assert_eq!(rider.bulk(), horse.size);
    assert!(rider.speed() > person(B, 0, 0).speed());
}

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

#[test]
fn dismounting_leads_the_horse_off_and_needs_a_horse() {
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
            vec![mounted(A, 0, 3), spirit(B, 1, 5, "mahni"), {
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
            mob: MobId::new("mahni")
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

#[test]
fn wraiths_withdraw_in_daylight_and_come_on_at_night() {
    let mut world = world();
    world.hour = 22;
    meet(&mut world, "mahni", 2);
    let active = world.fight.as_mut().unwrap();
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

    // Played by day, they leave the fight and the party is left the field.
    let mut world = self::world();
    world.hour = 12;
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
}

/// The sun sets the wraiths' daylight (Pixel Vista roadmap step 58): with
/// a fixed date at the slice's latitude (45° north), the same hour is light
/// in summer and dark in winter.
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
    let active = world.fight.as_ref().expect("the fight goes on at night");
    assert!(!active.fight.ai.daylight);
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

#[test]
fn a_party_on_horseback_fights_mounted_and_a_killed_horse_stays_dead() {
    let mut world = world();
    world
        .apply(Command::SetTravelMode {
            mode: TravelMode::Horse,
        })
        .unwrap();
    let player = world.player_id().unwrap();
    meet(&mut world, "wolf", 2);
    let active = world.fight.as_mut().unwrap();
    let rider = *active
        .people
        .iter()
        .find(|(_, id)| **id == player)
        .unwrap()
        .0;
    let me = active.fight.fighters.get_mut(&rider).unwrap();
    assert!(me.ridden().is_some(), "the player rides into the fight");
    assert!(world.horses.contains_key(&player));

    // The horse is killed and the wolves are beaten.
    let active = world.fight.as_mut().unwrap();
    active
        .fight
        .fighters
        .get_mut(&rider)
        .unwrap()
        .mount
        .as_mut()
        .unwrap()
        .state = MountState::Killed;
    let wolves: Vec<ActorKey> = active.mobs.keys().copied().collect();
    for key in &wolves {
        let f = active.fight.fighters.get_mut(key).unwrap();
        f.health = 0;
        f.standing = Standing::Downed;
    }
    world
        .apply(Command::SubmitPlans {
            plans: BTreeMap::new(),
        })
        .unwrap();
    let mut events = Vec::new();
    for key in wolves {
        events.extend(
            world
                .apply(Command::ChooseFate {
                    fighter: key,
                    fate: varif_core::combat::Fate::Leave,
                })
                .unwrap(),
        );
    }
    assert!(events.contains(&Event::HorseKilled { rider: player }));
    assert!(events.contains(&Event::TravelModeChanged {
        mode: TravelMode::OnFoot
    }));
    assert!(world.horses[&player].dead);
    assert_eq!(world.travel_mode, TravelMode::OnFoot);

    // Back on horseback, the rider with a dead horse fights on foot.
    world
        .apply(Command::SetTravelMode {
            mode: TravelMode::Horse,
        })
        .unwrap();
    meet(&mut world, "wolf", 2);
    let active = world.fight.as_ref().unwrap();
    assert!(active.fight.fighter(rider).unwrap().mount.is_none());
}
