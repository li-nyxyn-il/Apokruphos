//! Fights in real time on the ground ([`varif_core::combat::live`]).

use std::collections::{BTreeMap, BTreeSet};
use varif_core::chunk::BLOCKED;
use varif_core::combat::live::bouts::{bout, weigh, Band, ARMS};
use varif_core::combat::live::{
    rules, Doing, Footing, Hand, Live, Spot, Style, Tell, Way, Words, CELL,
};
use varif_core::combat::{
    ActorKey, AiProfile, Archetype, Cell, CombatEvent, Combatant, Contact, Fight, FightCause,
    FightGrid, Grasp, Mount, MountState, Outcome, Side, Standing, Stands, Weapon, WeaponClass,
    WhiffReason, FOES,
};
use varif_core::mob::Spirit;
use varif_core::rites::RiteLore;
use varif_core::space::WorldCell;
use varif_core::{load_world, Command, CommandError, EquipSlot, Event, World};

mod common;
use common::FIRST_LEG;

/// Flat ground, but for the cells nobody can walk on.
#[derive(Default)]
struct Field(BTreeSet<(i32, i32)>);

impl Footing for Field {
    fn at(&self, cell: WorldCell) -> Option<(i16, u8)> {
        let blocked = self.0.contains(&(cell.x, cell.y));
        Some((0, if blocked { BLOCKED } else { 0 }))
    }
}

const PLAYER: ActorKey = ActorKey(1);

fn cell(x: i32, y: i32) -> Spot {
    Spot::middle(WorldCell::new(x, y))
}

/// The player at the middle of the field against `foes`, each a fighting
/// style, a place and the changes that make it who it is.
fn against(seed: u64, foes: &[(Archetype, Spot)]) -> (Fight, Live) {
    let armed = |key, side| Combatant {
        weapon: Weapon {
            min: 10,
            max: 20,
            class: WeaponClass::Blade,
            ..Weapon::FISTS
        },
        ..Combatant::new(key, side, Cell::new(0, 0))
    };
    let mut fighters = vec![armed(PLAYER, Side::PARTY)];
    let mut at = BTreeMap::from([(PLAYER, (cell(0, 0), Way::EAST))]);
    let mut profiles = BTreeMap::new();
    for (i, &(archetype, spot)) in foes.iter().enumerate() {
        let key = ActorKey(10 + i as u64);
        fighters.push(armed(key, FOES));
        at.insert(key, (spot, Way { x: -1024, y: 0 }));
        profiles.insert(key, AiProfile::new(archetype, 60, Cell::new(0, 0)));
    }
    let grid = FightGrid {
        origin: Some(WorldCell::new(0, 0)),
        ..FightGrid::open(1, 1)
    };
    let mut fight = Fight::new(1, seed, grid, fighters);
    fight.ai.profiles = profiles;
    let live = Live::new(&fight, Some(PLAYER), &at, &BTreeMap::new());
    (fight, live)
}

fn hand(at: Spot, facing: Way) -> Hand {
    Hand {
        at,
        facing,
        strike: false,
        hold: false,
        guard: false,
        sprint: false,
        grab: false,
        speak: None,
        get_down: false,
    }
}

/// The player strikes at the nearest foe whenever they can, for `ticks`.
fn swing(fight: &mut Fight, live: &mut Live, ground: &Field, ticks: u32) -> Vec<CombatEvent> {
    let mut events = Vec::new();
    for _ in 0..ticks {
        let me = live.bodies[&PLAYER].at;
        let up = |key: &ActorKey| fight.fighters[key].is_up() && *key != PLAYER;
        let foes = live.bodies.iter().filter(|(key, _)| up(key));
        let nearest = foes
            .map(|(_, body)| body.at)
            .min_by_key(|at| at.distance(me));
        let facing = nearest.and_then(|at| Way::between(me, at));
        let hand = Hand {
            strike: true,
            ..hand(me, facing.unwrap_or(Way::EAST))
        };
        events.extend(live.tick(fight, ground, Some(&hand)));
    }
    events
}

#[test]
fn the_numbers_in_the_file_are_sound() {
    assert_eq!(rules().problems(), Vec::<String>::new());
    // The chance to hit, and how many in 100 of such a fighter's blows miss
    // and glance.
    for (clean, misses, glances) in [
        (5, 35, 60),
        (35, 20, 45),
        (65, 5, 30),
        (75, 0, 25),
        (95, 0, 5),
    ] {
        let of = |contact| {
            let blows = (0..100).map(|draw| rules().blows.contact(draw, clean, false));
            blows.filter(|c| *c == contact).count() as u32
        };
        assert_eq!(of(None), misses, "at {clean}");
        assert_eq!(of(Some(Contact::Glancing)), glances, "at {clean}");
        assert_eq!(of(Some(Contact::Clean)), clean);
        assert_eq!(
            rules().blows.contact(0, clean, true),
            Some(Contact::Guarded)
        );
    }
}

#[test]
fn the_same_hands_give_the_same_fight() {
    let foes = [
        (Archetype::Brawler, cell(4, 0)),
        (Archetype::Raider, cell(5, 3)),
        (Archetype::PackHunter, cell(6, -3)),
    ];
    let play = |seed| {
        let (mut fight, mut live) = against(seed, &foes);
        let mut events = swing(&mut fight, &mut live, &Field::default(), 70);
        // A save in the middle changes nothing.
        let saved = ron::to_string(&(&fight, &live)).unwrap();
        let (mut fight, mut live): (Fight, Live) = ron::from_str(&saved).unwrap();
        events.extend(swing(&mut fight, &mut live, &Field::default(), 1_200));
        (events, fight)
    };
    let (events, fight) = play(7);
    assert!(events.iter().any(|e| matches!(
        e,
        CombatEvent::AttackResolved {
            attacker: PLAYER,
            hit: true,
            ..
        }
    )));
    assert!(events
        .iter()
        .any(|e| matches!(e, CombatEvent::AttackResolved { target: PLAYER, .. })));
    let on_their_feet = fight.fighters.values().filter(|f| f.is_up()).count();
    assert!(on_their_feet < 4, "a minute brings someone down");
    assert_eq!((events, fight), play(7));
    assert_ne!(play(7).0, play(8).0);
}

#[test]
fn a_blow_strikes_whoever_is_in_reach_and_in_front() {
    let west = Way { x: -1024, y: 0 };
    // How far off the foe stands in cells, where the player looks, and
    // whether the blow finds the foe.
    for (off, facing, found) in [
        (1, Way::EAST, true),
        (1, west, false),
        (3, Way::EAST, false),
    ] {
        let (mut fight, mut live) = against(3, &[(Archetype::Brawler, cell(off, 0))]);
        fight.ai.unaware.insert(ActorKey(10));
        // Far enough not to be noticed, or it would step in.
        let press = Hand {
            strike: true,
            ..hand(cell(0, 0), facing)
        };
        let mut events = live.tick(&mut fight, &Field::default(), Some(&press));
        for _ in 1..rules().arms["sword"].wind {
            assert!(matches!(live.bodies[&PLAYER].doing, Doing::Winding { .. }));
            events.extend(live.tick(
                &mut fight,
                &Field::default(),
                Some(&hand(cell(0, 0), facing)),
            ));
        }
        let struck = events.iter().any(|e| {
            matches!(
                e,
                CombatEvent::AttackResolved {
                    attacker: PLAYER,
                    ..
                }
            )
        });
        assert_eq!(struck, found, "{off} cells off");
        // And the player was told so beforehand.
        assert_eq!(!live.in_the_way(&fight).is_empty(), found);
    }
}

#[test]
fn a_bow_stays_drawn_until_it_is_let_go() {
    let (mut fight, _) = against(3, &[(Archetype::Brawler, cell(12, 0))]);
    fight.ai.unaware.insert(ActorKey(10));
    let me = fight.fighters.get_mut(&PLAYER).unwrap();
    me.weapon.class = WeaponClass::Bow;
    let at =
        [(PLAYER, cell(0, 0)), (ActorKey(10), cell(12, 0))].map(|(k, at)| (k, (at, Way::EAST)));
    let mut live = Live::new(&fight, Some(PLAYER), &at.into(), &BTreeMap::new());
    assert_eq!(live.in_the_way(&fight), [ActorKey(10)]);
    let ground = Field::default();
    let look = hand(cell(0, 0), Way::EAST);
    let draw = Hand {
        strike: true,
        hold: true,
        ..look
    };
    let hold = Hand {
        strike: false,
        ..draw
    };
    let lower = Hand {
        guard: true,
        ..hold
    };
    let mut play = |live: &mut Live, hand: &Hand, ticks| {
        for _ in 0..ticks {
            live.tick(&mut fight, &ground, Some(hand));
        }
        (live.bodies[&PLAYER].doing, live.arrows.len())
    };
    play(&mut live, &draw, 1);
    let drawn = play(&mut live, &hold, 40);
    assert!(matches!(drawn, (Doing::Winding { left: 1, .. }, 0)));
    assert_eq!(play(&mut live, &lower, 1), (Doing::Ready, 0));
    play(&mut live, &draw, 40);
    let loosed = play(&mut live, &look, 1);
    assert!(
        matches!(loosed, (Doing::Recovering { .. }, 1)),
        "{loosed:?}"
    );
}

/// Each of the ways to tell a companion what to do, and where it has them
/// after some seconds, with a foe standing far off who has seen nobody.
#[test]
fn a_companion_does_as_they_are_told() {
    const FRIEND: ActorKey = ActorKey(2);
    const FOE: ActorKey = ActorKey(10);
    let there = cell(0, 9);
    for (told, stands) in [
        (vec![Tell::Fight(Style::Press)], cell(12, 0)),
        (vec![Tell::Fight(Style::Close)], cell(2, 0)),
        (vec![Tell::Fight(Style::Hold)], cell(2, 0)),
        (vec![Tell::Fight(Style::Back)], cell(-6, 0)),
        (vec![Tell::Go(there)], there),
        (vec![Tell::Go(there), Tell::Strike(FOE)], cell(12, 0)),
    ] {
        let (mut fight, _) = against(3, &[(Archetype::Brawler, cell(12, 0))]);
        let friend = Combatant {
            key: FRIEND,
            ..fight.fighters[&PLAYER].clone()
        };
        fight.fighters.insert(FRIEND, friend);
        fight.ai.unaware.insert(FOE);
        let at = [
            (PLAYER, cell(0, 0)),
            (FRIEND, cell(2, 0)),
            (FOE, cell(12, 0)),
        ]
        .map(|(key, at)| (key, (at, Way::EAST)));
        let mut live = Live::new(&fight, Some(PLAYER), &at.into(), &BTreeMap::new());
        for tell in &told {
            assert!(live.tell(&fight, FRIEND, *tell), "{tell:?}");
        }
        for _ in 0..100 {
            live.tick(
                &mut fight,
                &Field::default(),
                Some(&hand(cell(0, 0), Way::EAST)),
            );
        }
        let off = live.bodies[&FRIEND].at.distance(stands);
        assert!(off < 4 * CELL, "{told:?}: {} cells off", off / CELL);
        assert!(
            !live.tell(&fight, PLAYER, told[0]),
            "nobody tells the player"
        );
        assert!(!live.tell(&fight, FOE, told[0]));
        // A foe who is down is nobody's to strike any more.
        fight.fighters.get_mut(&FOE).unwrap().standing = Standing::Downed;
        live.tick(&mut fight, &Field::default(), None);
        assert_eq!(live.bodies[&FRIEND].orders.strike, None);
    }
}

/// Someone the player takes hold of goes where the player goes and does
/// nothing else, until they break free, are thrown down or give up.
#[test]
fn someone_held_can_only_struggle() {
    const FOE: ActorKey = ActorKey(10);
    let field = Field::default();
    let still = hand(cell(0, 0), Way::EAST);
    let grab = Hand {
        grab: true,
        ..still
    };
    // A fight in which the player has just taken hold of the foe, if they
    // could.
    let held = |seed, size| {
        let (mut fight, mut live) = against(seed, &[(Archetype::Brawler, cell(1, 0))]);
        fight.fighters.get_mut(&FOE).unwrap().size = size;
        let mut events = live.tick(&mut fight, &field, Some(&grab));
        for _ in 0..6 {
            events.extend(live.tick(&mut fight, &field, Some(&still)));
        }
        let what = |event: &CombatEvent| match event {
            CombatEvent::Grappled { how, .. } => Some(*how),
            _ => None,
        };
        let how = events.iter().find_map(what);
        assert_eq!(how == Some(Grasp::Taken), live.grip.is_some());
        (fight, live, how)
    };
    let mut ends = BTreeMap::new();
    for seed in 0..40 {
        assert_eq!(held(seed, 4).2, Some(Grasp::Slipped), "far too big");
        let (mut fight, mut live, how) = held(seed, 1);
        *ends.entry(how).or_insert(0) += 1;
        if live.grip.is_none() {
            continue;
        }
        // They come along, and strike nobody.
        let health = fight.fighters[&PLAYER].health;
        let at = |n: i64| Spot {
            y: still.at.y + n * CELL / 20,
            ..still.at
        };
        for n in 1..=40 {
            live.tick(&mut fight, &field, Some(&hand(at(n), Way::EAST)));
            if live.grip.is_none() {
                break;
            }
            assert_eq!(live.bodies[&FOE].doing, Doing::Ready);
            assert!(live.bodies[&FOE].at.distance(at(n)) < CELL);
            assert_eq!(fight.fighters[&PLAYER].health, health);
        }
        if live.grip.is_none() {
            *ends.entry(Some(Grasp::BrokeFree)).or_insert(0) += 1;
            continue;
        }
        let (mut asked, mut told) = (fight.clone(), live.clone());
        let throw = Hand {
            strike: true,
            ..hand(at(40), Way::EAST)
        };
        live.tick(&mut fight, &field, Some(&throw));
        assert!(live.grip.is_none() && live.bodies[&FOE].is_floored());
        let lies = live.bodies[&FOE].at;
        for _ in 0..rules().grapple.lies_for - 1 {
            live.tick(&mut fight, &field, Some(&hand(at(40), Way::EAST)));
            assert_eq!(live.bodies[&FOE].at, lies);
        }
        live.tick(&mut fight, &field, Some(&hand(at(40), Way::EAST)));
        assert!(!live.bodies[&FOE].is_floored(), "up again");
        // Half dead and told to give up, most do before they get loose.
        asked.fighters.get_mut(&FOE).unwrap().health = 5;
        let tell = Hand {
            guard: true,
            ..hand(at(40), Way::EAST)
        };
        for _ in 0..200 {
            told.tick(&mut asked, &field, Some(&tell));
        }
        if asked.fighters[&FOE].standing == Standing::Yielded {
            *ends.entry(Some(Grasp::LetGo)).or_insert(0) += 1;
        }
    }
    let of = |how| ends.get(&Some(how)).copied().unwrap_or(0);
    assert!(of(Grasp::Taken) > 20 && of(Grasp::Slipped) > 3, "{ends:?}");
    assert!(of(Grasp::BrokeFree) > 1 && of(Grasp::LetGo) > 5, "{ends:?}");
}

/// A wraith is met with words: a blade passes through it, a ward is raised or
/// a friend's name called, and the two halves of the rite hold it and then end
/// it. Someone who knows the litany speaks it unasked.
#[test]
fn a_wraith_is_met_with_words() {
    const FRIEND: ActorKey = ActorKey(2);
    const WRAITH: ActorKey = ActorKey(10);
    let field = Field::default();
    let lore = RiteLore {
        litany: true,
        names: Vec::new(),
        yhlgori: 5,
        kraiark: true,
        skill: 10,
    };
    // The player and a friend, with a wraith three cells off that has harmed
    // nobody yet; `by` knows the litany.
    let meet = |seed, by: Option<ActorKey>| {
        let (mut fight, _) = against(seed, &[(Archetype::Brawler, cell(3, 0))]);
        let friend = Combatant {
            key: FRIEND,
            ..fight.fighters[&PLAYER].clone()
        };
        fight.fighters.insert(FRIEND, friend);
        fight.fighters.get_mut(&WRAITH).unwrap().spirit = Some(Spirit::Wraith);
        if let Some(by) = by {
            fight.fighters.get_mut(&by).unwrap().rites = lore.clone();
        }
        let at = [
            (PLAYER, cell(0, 0)),
            (FRIEND, cell(-1, 1)),
            (WRAITH, cell(3, 0)),
        ]
        .map(|(key, at)| (key, (at, Way::EAST)));
        let live = Live::new(&fight, Some(PLAYER), &at.into(), &BTreeMap::new());
        (fight, live)
    };
    let still = hand(cell(0, 0), Way::EAST);
    let say = |words| Hand {
        speak: Some(words),
        ..still
    };
    let play = |(fight, live): &mut (Fight, Live), first: Hand, ticks: u32| {
        let mut events = live.tick(fight, &field, Some(&first));
        for _ in 1..ticks {
            events.extend(live.tick(fight, &field, Some(&still)));
        }
        events
    };

    let mut met = meet(1, None);
    play(&mut met, say(Words::Ward), 45);
    assert!(met.0.fighters[&PLAYER].ward > 0);
    assert!(met.0.fighters[&FRIEND].ward > 0, "they ward themselves");
    let mut met = meet(1, None);
    play(&mut met, say(Words::Rite(WRAITH)), 2);
    assert_eq!(met.1.says(PLAYER), None, "not without the litany");
    let mut met = meet(1, None);
    let called = play(&mut met, say(Words::Name(FRIEND)), 45);
    assert!(called
        .iter()
        .any(|e| matches!(e, CombatEvent::NameCalled { target: FRIEND, .. })));
    let struck = swing(&mut met.0, &mut met.1, &field, 60);
    let passes = |e: &CombatEvent| matches!(e, CombatEvent::StrikeWhiffed { reason, .. } if *reason == WhiffReason::PassedThrough);
    assert!(struck.iter().any(passes) && met.0.fighters[&WRAITH].health > 0);
    assert!(met.1.in_the_way(&met.0).is_empty());

    let mut ended = [0, 0];
    for seed in 0..12 {
        let mut met = meet(seed, Some(PLAYER));
        for _ in 0..2 {
            play(&mut met, say(Words::Rite(WRAITH)), 62);
            let held = met.0.fighters[&WRAITH].bound;
            assert!(held.is_none_or(|bound| bound.by == PLAYER));
        }
        ended[0] += u32::from(met.0.fighters[&WRAITH].banished);
        let mut met = meet(seed, Some(FRIEND));
        play(&mut met, still, 200);
        ended[1] += u32::from(met.0.fighters[&WRAITH].banished);
    }
    assert!(ended[0] > 4 && ended[1] > 4, "{ended:?}");
}

#[test]
fn whoever_runs_stays_in_the_fight_until_let_go() {
    let (mut fight, mut live) = against(5, &[(Archetype::Skittish, cell(3, 0))]);
    let still = hand(cell(0, 0), Way::EAST);
    let ground = Field::default();
    live.tick(&mut fight, &ground, Some(&still));
    assert_eq!(live.let_go(&mut fight), None, "too near");
    for _ in 0..2_400 {
        live.tick(&mut fight, &ground, Some(&still));
    }
    let gone = live.bodies[&ActorKey(10)].at.distance(cell(0, 0)) / CELL;
    assert!(gone >= i64::from(rules().run_for) && gone < 80, "{gone}");
    assert_eq!(fight.outcome, None, "the game never ends the chase");
    assert!(live.let_go(&mut fight).is_some());
    assert_eq!(fight.outcome, Some(Outcome::Won(Side::PARTY)));
    assert_eq!(fight.fighters[&ActorKey(10)].standing, Standing::Fled);
}

/// Casimir, 31 Dec 2026: a bison may run, but once it is hit it turns and
/// attacks, and does not run again. The rest of the herd goes on running.
#[test]
fn a_hunted_animal_turns_on_whoever_hits_it_and_never_runs_again() {
    let (mut fight, mut live) = against(
        11,
        &[
            (Archetype::Avoider, cell(1, 0)),
            (Archetype::Avoider, cell(12, 0)),
        ],
    );
    let (hit, other) = (ActorKey(10), ActorKey(11));
    let foe = fight.fighters.get_mut(&hit).unwrap();
    (foe.max_health, foe.health) = (400, 400);
    let hunter = fight.fighters.get_mut(&PLAYER).unwrap();
    (hunter.max_health, hunter.health) = (400, 400);
    let ground = Field::default();
    let full = fight.fighters[&hit].health;
    let mut ticks = 0;
    while fight.fighters[&hit].health == full {
        swing(&mut fight, &mut live, &ground, 1);
        // It keeps close enough to be hit.
        if fight.fighters[&hit].health == full {
            live.bodies.get_mut(&hit).unwrap().at = cell(1, 0);
        }
        ticks += 1;
        assert!(ticks < 2_000, "never hit");
    }
    assert!(!fight.ai.broken.contains(&hit), "it turns at once");
    assert_eq!(
        fight.ai.profiles[&hit].archetype,
        Archetype::Provoked,
        "and means it"
    );
    // It comes at the hunter and strikes, and stays when badly hurt.
    fight.fighters.get_mut(&hit).unwrap().health = 40;
    let before = fight.fighters[&PLAYER].health;
    let still = hand(cell(0, 0), Way::EAST);
    for _ in 0..600 {
        live.tick(&mut fight, &ground, Some(&still));
        assert!(!fight.ai.broken.contains(&hit), "it never runs again");
    }
    assert!(
        fight.fighters[&PLAYER].health < before,
        "it hurts the hunter"
    );
    assert!(fight.ai.broken.contains(&other), "the others run");
}

/// It goes for the one who hit it, past someone of theirs who stands nearer.
#[test]
fn a_hurt_animal_goes_past_others_to_get_at_whoever_hit_it() {
    let (mut fight, mut live) = against(
        11,
        &[
            (Archetype::Avoider, cell(1, 0)),
            (Archetype::Anchor, cell(2, 1)),
        ],
    );
    let (hit, friend) = (ActorKey(10), ActorKey(11));
    fight.fighters.get_mut(&friend).unwrap().side = Side::PARTY;
    // The friend only guards.
    fight.ai.broken.insert(friend);
    for fighter in fight.fighters.values_mut() {
        (fighter.max_health, fighter.health) = (400, 400);
    }
    let ground = Field::default();
    for ticks in 0.. {
        assert!(ticks < 2_000, "never hit");
        live.bodies.get_mut(&hit).unwrap().at = cell(1, 0);
        swing(&mut fight, &mut live, &ground, 1);
        if fight.fighters[&hit].health < 400 {
            break;
        }
    }
    let away = hand(cell(-6, 0), Way::EAST);
    for _ in 0..400 {
        live.tick(&mut fight, &ground, Some(&away));
    }
    assert!(fight.fighters[&PLAYER].health < 400, "it went for them");
    assert_eq!(fight.fighters[&friend].health, 400);
}

#[test]
fn the_party_is_away_once_everyone_after_it_is_far_behind() {
    let (mut fight, mut live) = against(5, &[(Archetype::Brawler, cell(6, 0))]);
    let mut at = cell(0, 0);
    for _ in 0..1_200 {
        at.x -= CELL / 4;
        live.tick(&mut fight, &Field::default(), Some(&hand(at, Way::EAST)));
    }
    assert_eq!(fight.outcome, Some(Outcome::Won(FOES)));
    assert_eq!(fight.fighters[&PLAYER].standing, Standing::Fled);
}

#[test]
fn a_foe_finds_its_way_round_a_wall() {
    // A wall with its one gap far to the side.
    let wall = Field((-12..12).filter(|&y| y != 9).map(|y| (3, y)).collect());
    let (mut fight, mut live) = against(2, &[(Archetype::Brawler, cell(6, 0))]);
    let still = hand(cell(0, 0), Way::EAST);
    let mut struck = false;
    for _ in 0..400 {
        let events = live.tick(&mut fight, &wall, Some(&still));
        struck |= events
            .iter()
            .any(|e| matches!(e, CombatEvent::AttackResolved { target: PLAYER, .. }));
        let stands = live.bodies[&ActorKey(10)].at.cell();
        assert_ne!(
            wall.at(stands),
            Some((0, BLOCKED)),
            "in the wall at {stands:?}"
        );
    }
    assert!(struck);
}

/// On horseback the player goes at the horse's pace and tires the horse, and
/// cannot take hold of anyone. Everyone gets down together, and whoever has
/// the horse killed under them lies where they fell.
#[test]
fn riders_get_down_or_are_thrown() {
    const FRIEND: ActorKey = ActorKey(2);
    const FOE: ActorKey = ActorKey(10);
    let field = Field::default();
    let horse = Mount {
        health: 1,
        max_health: 120,
        fatigue: 100,
        resilience: 100,
        armour: 0,
        pace: 24,
        size: 3,
        wounds: Vec::new(),
        state: MountState::Ridden,
    };
    let ride = |seed| {
        let (mut fight, _) = against(seed, &[(Archetype::Brawler, cell(2, 0))]);
        fight.fighters.get_mut(&PLAYER).unwrap().mount = Some(horse.clone());
        let friend = Combatant {
            key: FRIEND,
            ..fight.fighters[&PLAYER].clone()
        };
        fight.fighters.insert(FRIEND, friend);
        let at = [
            (PLAYER, cell(-6, 0)),
            (FRIEND, cell(0, 0)),
            (FOE, cell(2, 0)),
        ]
        .map(|(key, at)| (key, (at, Way::EAST)));
        let live = Live::new(&fight, Some(PLAYER), &at.into(), &BTreeMap::new());
        (fight, live)
    };
    let still = hand(cell(-6, 0), Way::EAST);

    let (mut fight, mut live) = ride(1);
    assert_eq!(live.pace(&fight, false), 150);
    let grab = Hand {
        grab: true,
        ..still
    };
    live.tick(&mut fight, &field, Some(&grab));
    assert_eq!(live.bodies[&PLAYER].doing, Doing::Ready);
    let tired = |fight: &Fight| {
        let me = &fight.fighters[&PLAYER];
        (me.fatigue, me.mount.as_ref().unwrap().fatigue)
    };
    let before = tired(&fight);
    let mut at = still.at;
    for _ in 0..60 {
        at.x -= 100;
        let runs = Hand {
            at,
            sprint: true,
            ..still
        };
        live.tick(&mut fight, &field, Some(&runs));
    }
    assert_eq!(tired(&fight).0, before.0);
    assert!(tired(&fight).1 < before.1);
    let gets_down = Hand {
        at,
        get_down: true,
        ..still
    };
    let (mut fight, mut live) = ride(1);
    live.tick(&mut fight, &field, Some(&gets_down));
    for rider in [PLAYER, FRIEND] {
        assert!(fight.fighters[&rider].ridden().is_none(), "{rider:?}");
    }
    assert_eq!(live.pace(&fight, false), rules().pace.recovering);

    let mut thrown = 0;
    for seed in 0..8 {
        let (mut fight, mut live) = ride(seed);
        for _ in 0..200 {
            let events = live.tick(&mut fight, &field, Some(&still));
            if events.contains(&CombatEvent::MountKilled { rider: FRIEND }) {
                assert!(live.bodies[&FRIEND].is_floored());
                thrown += 1;
            }
        }
    }
    assert!(thrown > 2, "{thrown}");
}

/// PLACEHOLDER balance (`sim-arms`): three against three, no kind of weapon is
/// hopeless against another, and the dearest beats the cheapest. A party holds
/// its own against as many foes and one more, and not against twice as many.
#[test]
fn every_weapon_has_a_chance_and_numbers_tell() {
    for (i, a) in ARMS.into_iter().enumerate() {
        for b in &ARMS[i + 1..] {
            let won = weigh(a, b, 3, 12);
            assert!((5..=95).contains(&won), "{a} against {b}: {won}");
        }
    }
    assert!(weigh(ARMS[0], ARMS[ARMS.len() - 1], 3, 12) > 55);
    let party = Band::of(3, "sword");
    let wins = |many| {
        let foes = Band {
            many,
            archetype: Archetype::Raider,
            morale: 60,
            ..party
        };
        let won = |seed: &u64| bout(party, foes, *seed) == Some(Side::PARTY);
        (0..20).filter(won).count()
    };
    let won = [3, 4, 6].map(wins);
    assert!(won[0] > 15 && won[1] > 5 && won[2] < 5, "{won:?}");
}

/// PLACEHOLDER balance: a pack of wolves does not lose heart while it is led
/// (Casimir, 31 Dec 2026), and three people with swords still see the
/// biggest pack off.
#[test]
fn a_pack_of_wolves_can_be_beaten() {
    let wins = |many| {
        let wolves = Band {
            many,
            arm: "wolf",
            archetype: Archetype::PackHunter,
            morale: 55,
        };
        let won = |&seed: &u64| bout(Band::of(3, "sword"), wolves, seed) == Some(Side::PARTY);
        (0..20).filter(won).count()
    };
    assert!(wins(5) > 14);
}

/// Two of the species `mob` come for the party, who stand on open ground.
fn on_the_ground(mob: &str) -> World {
    begin(mob, load_world(FIRST_LEG).unwrap())
}

fn begin(mob: &str, mut world: World) -> World {
    let mob = varif_core::MobId::new(mob);
    world.apply(Command::MeetMobs { mob, count: 2 }).unwrap();
    world.fight.as_mut().unwrap().mobs_stood = vec![WorldCell::new(4, 0), WorldCell::new(4, 2)];
    let stands = Stands {
        player: cell(0, 0),
        facing: Way::EAST,
        people: BTreeMap::new(),
    };
    assert!(world.fight_here(&Field::default(), &stands));
    world
}

#[test]
fn a_fight_in_the_world_is_fought_where_the_party_stands() {
    let mut world = on_the_ground("wolf");
    let live = world.fight.as_ref().unwrap().live.as_ref().unwrap();
    assert_eq!(live.bodies[&live.player.unwrap()].at, cell(0, 0));
    let wolves = live.bodies.values().filter(|b| b.at.x >= 4 * CELL).count();
    assert_eq!(wolves, 2, "they come from where they stood");
    // No rounds any more, and no calling off a fight that is still on.
    assert_eq!(
        world.apply(Command::AutoResolve),
        Err(CommandError::InFight)
    );
    assert!(matches!(
        world.let_them_go(),
        Err(CommandError::StillNear(_))
    ));

    let (hour, minute) = (world.hour, world.minute);
    let press = Hand {
        strike: true,
        ..hand(cell(0, 0), Way::EAST)
    };
    let mut events = Vec::new();
    for _ in 0..61 * 20 {
        if world
            .fight
            .as_ref()
            .is_none_or(|a| a.fight.outcome.is_some())
        {
            break;
        }
        events.extend(world.fight_on(&Field::default(), &[press]).unwrap());
    }
    let harmed = events.iter().any(|e| match e {
        Event::FightRound { events, .. } => events
            .iter()
            .any(|e| matches!(e, CombatEvent::AttackResolved { damage: 1.., .. })),
        _ => false,
    });
    assert!(harmed);
    if world
        .fight
        .as_ref()
        .is_some_and(|a| a.fight.outcome.is_none())
    {
        assert_ne!(
            (world.hour, world.minute),
            (hour, minute),
            "a minute has passed"
        );
    }
    let cause = world.fight.as_ref().map(|a| a.cause.clone());
    assert!(cause.is_none_or(|cause| matches!(cause, FightCause::Encounter { .. })));
}

/// Wraiths come for the party in the dark, and leave once it is light.
#[test]
fn wraiths_leave_by_daylight() {
    for (hour, leaves) in [(0, false), (12, true)] {
        let mut world = on_the_ground("mahni");
        world.hour = hour;
        let far = |world: &World| {
            let live = world.fight.as_ref().unwrap().live.as_ref().unwrap();
            let mut ways = live.bodies.values().map(|body| body.at.x);
            ways.next_back().unwrap()
        };
        let began = far(&world);
        let still = hand(cell(0, 0), Way::EAST);
        world.fight_on(&Field::default(), &[still; 40]).unwrap();
        assert_eq!(far(&world) > began, leaves, "at {hour}");
    }
}

/// How far the player gets in a second, in hundredths of their usual walk.
fn pace(world: &World, sprint: bool) -> u32 {
    let active = world.fight.as_ref().unwrap();
    active.live.as_ref().unwrap().pace(&active.fight, sprint)
}

/// Someone who sprints catches the quickest game there is, for as long as
/// they have the breath, and still hurries after that.
#[test]
fn a_sprint_catches_a_deer() {
    let mut world = on_the_ground("deer");
    let active = world.fight.as_mut().unwrap();
    let live = active.live.as_ref().unwrap();
    let deer = active.fight.fighters.values().find(|f| f.mob.is_some());
    // Someone of speed 16 goes as fast as the player walks.
    let flees = deer.unwrap().speed() * rules().pace.running / 16;
    let player = live.player.unwrap();
    assert_eq!(pace(&world, false), 100);
    assert!(pace(&world, true) > flees + 25, "{flees}");

    let active = world.fight.as_mut().unwrap();
    active.fight.fighters.get_mut(&player).unwrap().fatigue = 0;
    let spent = pace(&world, true);
    assert!(spent > 100 && spent < rules().pace.sprinting, "{spent}");
}

/// Takes every weapon from everyone.
fn disarm(world: &mut World) {
    for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
        sheet.equipped.retain(|worn| worn.item.weapon().is_none());
        sheet.inventory.retain(|item| item.weapon().is_none());
    }
}

/// Puts a good of the merchants' in the player's pack.
fn packs(world: &mut World, good: &str) -> String {
    let item = varif_core::trade_book().good(good).unwrap().item.clone();
    let player = world.player_id().unwrap();
    let sheet = world.people[player.index()].sheet.as_mut().unwrap();
    let name = item.name.clone();
    sheet.inventory.push(item);
    name
}

#[test]
fn the_player_changes_weapons_in_a_fight() {
    let mut world = load_world(FIRST_LEG).unwrap();
    let player = world.player_id().unwrap();
    disarm(&mut world);
    let (sword, bow) = (packs(&mut world, "sword"), packs(&mut world, "long-bow"));
    let hold = |item: &str| Command::Equip {
        item: item.into(),
        slot: EquipSlot::MainHand,
        who: None,
    };
    world.apply(hold(&sword)).unwrap();
    let mut world = begin("wolf", world);
    let me = world.fight.as_ref().unwrap().live.as_ref().unwrap().player;
    let me = me.unwrap();
    let mine = |world: &World| {
        let active = world.fight.as_ref().unwrap();
        let body = active.live.as_ref().unwrap().bodies[&me];
        (active.fight.fighters[&me].clone(), body)
    };
    // It has been worn some by the time it is put away.
    let active = world.fight.as_mut().unwrap();
    active.fight.fighters.get_mut(&me).unwrap().weapon_left = Some(7);

    let change = world.next_weapon(None).unwrap();
    assert_eq!(change.len(), 2, "{change:?}");
    for command in change {
        world.apply(command).unwrap();
    }
    let (fighter, body) = mine(&world);
    assert_eq!(fighter.weapon.class, WeaponClass::Bow);
    assert_eq!(fighter.weapon_left, Some(120));
    assert_eq!(body.handling, rules().arms["long-bow"]);
    let of = rules().change_weapon;
    assert_eq!(body.doing, Doing::Changing { left: of, of });
    let sheet = world.person(player).unwrap().sheet.as_ref().unwrap();
    let put_away = sheet.inventory.iter().find(|item| item.name == sword);
    assert_eq!(put_away.unwrap().durability, 7);
    assert_eq!(sheet.in_slot(EquipSlot::MainHand).unwrap().name, bow);

    // Round again, with what is left of it.
    for command in world.next_weapon(None).unwrap() {
        world.apply(command).unwrap();
    }
    let (fighter, body) = mine(&world);
    assert_eq!(fighter.weapon.class, WeaponClass::Blade);
    assert_eq!(fighter.weapon_left, Some(7));
    assert_eq!(body.handling, rules().arms["sword"]);

    // Bare hands, and nothing but the hands.
    let empty = Command::Unequip {
        slot: EquipSlot::MainHand,
        who: None,
    };
    world.apply(empty).unwrap();
    let (fighter, body) = mine(&world);
    assert_eq!((fighter.weapon, fighter.weapon_left), (Weapon::FISTS, None));
    assert_eq!(body.handling, rules().fists);
    let coat = Command::Unequip {
        slot: EquipSlot::Body,
        who: None,
    };
    assert_eq!(world.apply(coat), Err(CommandError::NotInAFight));
}

/// Someone with one weapon has none to change to.
#[test]
fn one_weapon_cannot_be_changed() {
    let mut world = load_world(FIRST_LEG).unwrap();
    disarm(&mut world);
    let none = Err(CommandError::NoOtherWeapon);
    assert_eq!(world.next_weapon(None), none);
    packs(&mut world, "sword");
    // From bare hands to the sword, and no further.
    let change = world.next_weapon(None).unwrap();
    assert_eq!(change.len(), 1);
    world.apply(change[0].clone()).unwrap();
    assert_eq!(world.next_weapon(None), none);
}
