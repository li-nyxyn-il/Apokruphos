//! Rites and the litany (Rites and Wards design, step P2): the words, the
//! odds, the refusal without the litany, and a Kraiark teaching it. Then the
//! two halves of a rite (step P3): the naming binds a spirit, the reversal
//! sends it back. Then fighters who choose a rite themselves (step P4).

use std::collections::BTreeMap;
use varif_core::combat::{
    plan_side, ActorKey, Cell, CombatEvent, Combatant, Fight, FightGrid, HauntSource, Order, Plan,
    PlanError, ReasonTag, RiteHalf, RiteUnmoved, Side, Standing, WhiffReason, BOUND_ROUNDS, FOES,
    RITE_ODDS_TO_TRY, RITE_STEPS,
};
use varif_core::rites::{litany, RiteLack, RiteLore};
use varif_core::{
    load_world, load_world_with, Command, CommandError, DebugCommand, Event, FactionId, MobId,
    PersonId, Role, RoleId, Tongue, World,
};

mod common;
use common::FIRST_LEG;

/// The world as shipped, with its factions and people.
fn shipped_world() -> World {
    let factions = include_str!("../../../data/factions.ron");
    load_world_with(FIRST_LEG, Some(factions), &common::people()).unwrap()
}

fn mahni() -> MobId {
    MobId::new("mahni")
}

fn sheet_mut(world: &mut World, id: PersonId) -> &mut varif_core::Character {
    world.people[id.index()].sheet.as_mut().unwrap()
}

/// The litany is Hesseh's, letter for letter, and the placeholder reversal
/// is its phrases in reverse order.
#[test]
fn the_litany_is_hessehs_and_the_reversal_is_its_phrases_turned_round() {
    let words = litany();
    assert_eq!(
        words.litany,
        "ghyly vozt tyhl mah! ham lhyt tzov ylyhg! ni vi’iv in! mahni nogirav di’id varigon inham!"
    );
    let phrases = |text: &str| -> Vec<String> {
        text.split_inclusive('!')
            .map(|p| p.trim().to_string())
            .collect()
    };
    let mut turned = phrases(&words.litany);
    assert_eq!(turned.len(), 4);
    turned.reverse();
    assert_eq!(phrases(&words.reversal), turned);
    assert_eq!(words.names, [mahni()]);
}

#[test]
fn every_row_of_the_odds_counts_and_the_chance_stays_from_5_to_95() {
    let lore = |name: bool, yhlgori: bool, kraiark: bool| RiteLore {
        litany: true,
        names: if name { vec![mahni()] } else { vec![] },
        yhlgori: if yhlgori { 6 } else { 0 },
        kraiark,
        skill: 0,
    };
    let id = mahni();
    for (case, lore, willpower, chance) in [
        ("the litany alone", lore(false, false, false), 0, 40),
        ("the name", lore(true, false, false), 0, 60),
        ("Yhlgori", lore(false, true, false), 0, 60),
        ("willpower", lore(false, false, false), 79, 47),
        ("the office", lore(false, false, true), 0, 50),
        ("a capable player", lore(true, true, false), 100, 90),
        ("too sure is held to 95", lore(true, true, true), 100, 95),
    ] {
        let odds = lore.odds(willpower, Some(&id)).unwrap();
        assert_eq!(odds.chance, chance, "{case}");
    }
    let odds = lore(false, false, false).odds(100, Some(&id)).unwrap();
    assert_eq!(odds.missing, [RiteLack::Name, RiteLack::Yhlgori]);
    assert_eq!(
        odds.to_string(),
        "50% to speak the rite. Missing: the spirit's name, Yhlgori."
    );
    let whole = lore(true, true, false).odds(0, Some(&id)).unwrap();
    assert_eq!(whole.to_string(), "80% to speak the rite.");
    // Knowing one spirit's name is no help against another.
    let other = lore(true, false, false).odds(0, Some(&MobId::new("whyndigo")));
    assert_eq!(other.unwrap().chance, 40);
    // Everything but the litany is nothing.
    let without = RiteLore {
        litany: false,
        ..lore(true, true, true)
    };
    assert_eq!(without.odds(100, Some(&id)), None);
}

/// The player's key and the wraith's in a fight with one wraith a cell away.
fn meet_a_wraith(world: &mut World) -> (ActorKey, ActorKey) {
    world.hour = 23;
    world
        .apply(Command::MeetMobs {
            mob: mahni(),
            count: 1,
        })
        .unwrap();
    let player = world.player_id().unwrap();
    let active = world.fight.as_mut().unwrap();
    let me = *active
        .people
        .iter()
        .find(|(_, id)| **id == player)
        .unwrap()
        .0;
    let spirit = *active.mobs.keys().next().unwrap();
    let cell = active.fight.fighters[&me].cell;
    active.fight.fighters.get_mut(&spirit).unwrap().cell =
        varif_core::combat::Cell::new(cell.x + 1, cell.y);
    (me, spirit)
}

fn speak(me: ActorKey, spirit: ActorKey) -> Command {
    let plans: BTreeMap<ActorKey, Plan> = [(me, Plan::of([Order::Rite { target: spirit }]))].into();
    Command::SubmitPlans { plans }
}

#[test]
fn a_rite_without_the_litany_is_refused_and_changes_nothing() {
    let mut world = load_world(FIRST_LEG).unwrap();
    let (me, spirit) = meet_a_wraith(&mut world);
    let before = world.clone();
    let error = world.apply(speak(me, spirit)).unwrap_err();
    assert_eq!(error, CommandError::BadPlan(PlanError::NoLitany(me)));
    assert!(error.to_string().contains("litany"), "{error}");
    assert_eq!(world, before);
}

/// The person as someone who would teach, beside the party.
fn beside_the_party(world: &mut World, key: &str) -> PersonId {
    let id = world.person_by_key(key).unwrap();
    world.hour = 12;
    let (place, site) = (world.people[id.index()].at, world.people[id.index()].site);
    let mut debug = |command| world.apply(Command::Debug(command)).unwrap();
    debug(DebugCommand::Teleport { place, site });
    if let Some(cell) = world.npc_cell(id) {
        world
            .apply(Command::Debug(DebugCommand::TeleportCell { cell }))
            .unwrap();
    }
    id
}

fn the_offer(world: &World, id: PersonId) -> Option<usize> {
    world
        .dialogue_options(id)
        .iter()
        .position(|o| o.text.contains("litany"))
}

fn set_attitude(world: &mut World, person: PersonId, index: u32) {
    world.apply(Command::SetAttitude { person, index }).unwrap();
}

#[test]
fn a_kraiark_who_knows_the_litany_teaches_it_and_the_player_can_speak_it() {
    let mut world = shipped_world();
    let player = world.player_id().unwrap();
    let jhonnohj = beside_the_party(&mut world, "jhonnohj");
    set_attitude(&mut world, jhonnohj, 71);
    world.apply(Command::Interact { person: jhonnohj }).unwrap();
    let line = the_offer(&world, jhonnohj).expect("he offers it");
    let events = world.apply(Command::Say { line }).unwrap();
    assert!(events.contains(&Event::LitanyTaught { person: jhonnohj }));
    let sheet = world.people[player.index()].sheet.as_ref().unwrap();
    assert!(sheet.litany);
    assert_eq!(sheet.spirit_names, [mahni()]);
    assert_eq!(the_offer(&world, jhonnohj), None, "once is enough");
    world.apply(Command::EndConversation).unwrap();

    let (me, spirit) = meet_a_wraith(&mut world);
    let mut spoken = 0;
    for _ in 0..RITE_STEPS {
        let events = world.apply(speak(me, spirit)).unwrap();
        for event in &events {
            if let Event::FightRound { events, .. } = event {
                spoken += events
                    .iter()
                    .filter(|e| matches!(e, CombatEvent::RiteResolved { .. }))
                    .count();
            }
        }
        if spoken > 0 {
            break;
        }
    }
    assert!(spoken > 0, "the player speaks the rite");
}

#[test]
fn only_a_willing_kraiark_who_knows_it_offers_the_litany() {
    let world = shipped_world();
    let kraiark = RoleId::new(RoleId::KRAIARK);
    let offered = |key: &str, change: &dyn Fn(&mut World, PersonId)| {
        let mut world = world.clone();
        let id = beside_the_party(&mut world, key);
        change(&mut world, id);
        the_offer(&world, id).is_some()
    };
    for (case, key, expected, change) in [
        (
            "at 70",
            "jhonnohj",
            false,
            &(|w: &mut World, id| set_attitude(w, id, 70)) as &dyn Fn(&mut World, PersonId),
        ),
        ("at 71", "jhonnohj", true, &|w, id| set_attitude(w, id, 71)),
        ("Drazihaim's own", "drakos", true, &|w, id| {
            set_attitude(w, id, 71)
        }),
        ("a follower at 50", "jhonnohj", true, &|w, id| {
            sheet_mut(w, id).role = Role::Npc {
                follower: true,
                attitude: 50,
            };
        }),
        ("a Kraiark never taught it", "saelis", false, &|w, id| {
            set_attitude(w, id, 100)
        }),
        ("no longer a Kraiark", "jhonnohj", false, &|w, id| {
            set_attitude(w, id, 100);
            w.apply(Command::RemoveRole {
                faction: FactionId::ECUMENCI,
                role: RoleId::new(RoleId::KRAIARK),
                person: id,
            })
            .unwrap();
        }),
        ("a player who knows it", "jhonnohj", false, &|w, id| {
            set_attitude(w, id, 100);
            let player = w.player_id().unwrap();
            sheet_mut(w, player).learn_litany();
        }),
    ] {
        assert_eq!(offered(key, change), expected, "{case}");
    }
    // Every Kraiark holds the office, and so does the Hylvannus of Yhlgrym.
    // Three of them know the litany.
    let mut knows = Vec::new();
    for (index, person) in world.people.iter().enumerate() {
        let Some(sheet) = &person.sheet else { continue };
        let id = PersonId(index as u32);
        let holds = world.has_role(id, &FactionId::ECUMENCI, &kraiark);
        assert_eq!(
            holds,
            sheet.background.starts_with("Kraiark") || person.key == "hylvannus-ohtys",
            "{}",
            person.key
        );
        if sheet.litany {
            knows.push(person.key.as_str());
        }
    }
    knows.sort_unstable();
    assert_eq!(knows, ["drakos", "hylvannus-ohtys", "jhonnohj"]);
}

/// A Kraiark in the party brings the office into the fight, and the sheet
/// brings the rest.
#[test]
fn the_fight_knows_what_each_speaker_brings() {
    let mut world = shipped_world();
    let jhonnohj = beside_the_party(&mut world, "jhonnohj");
    world
        .apply(Command::Debug(DebugCommand::JoinParty { person: jhonnohj }))
        .unwrap();
    let (me, spirit) = meet_a_wraith(&mut world);
    let active = world.fight.as_ref().unwrap();
    let his = active
        .people
        .iter()
        .find(|(_, id)| **id == jhonnohj)
        .unwrap();
    let him = &active.fight.fighters[his.0];
    assert_eq!(
        him.rites,
        RiteLore {
            litany: true,
            names: vec![mahni()],
            yhlgori: 6,
            kraiark: true,
            skill: 0,
        }
    );
    assert_eq!(active.fight.fighters[&spirit].mob, Some(mahni()));
    assert!(!active.fight.fighters[&me].rites.kraiark);
}

#[test]
fn the_debug_menu_sets_what_a_person_knows() {
    let mut world = load_world(FIRST_LEG).unwrap();
    let player = world.player_id().unwrap();
    let mut debug = |command| world.apply(Command::Debug(command)).map(|_| ());
    debug(DebugCommand::SetLitany {
        person: player,
        on: true,
    })
    .unwrap();
    debug(DebugCommand::SetSpiritName {
        person: player,
        mob: MobId::new("whyndigo"),
        on: true,
    })
    .unwrap();
    debug(DebugCommand::SetSpiritName {
        person: player,
        mob: mahni(),
        on: false,
    })
    .unwrap();
    assert!(matches!(
        debug(DebugCommand::SetSpiritName {
            person: player,
            mob: MobId::new("wolf"),
            on: true,
        }),
        Err(CommandError::DebugRefused(_))
    ));
    let sheet = world.people[player.index()].sheet.as_ref().unwrap();
    assert!(sheet.litany);
    assert_eq!(sheet.spirit_names, [MobId::new("whyndigo")]);
}

/// A sheet from before the litany reads as knowing none of it, and writes
/// back without the new fields.
#[test]
fn an_older_sheet_knows_no_rite() {
    let world = load_world(FIRST_LEG).unwrap();
    let sheet = world.player().unwrap().sheet.clone().unwrap();
    assert!(!sheet.litany && sheet.spirit_names.is_empty());
    let text = ron::to_string(&sheet).unwrap();
    assert!(!text.contains("litany") && !text.contains("spirit_names"));
    assert_eq!(
        ron::from_str::<varif_core::Character>(&text).unwrap(),
        sheet
    );
    let mut taught = sheet;
    for (tongue, counts) in [(Tongue::Yhlgori, 6), (Tongue::Shentz, 0)] {
        taught.tongues = vec![tongue];
        assert_eq!(RiteLore::from_sheet(&taught).yhlgori, counts, "{tongue:?}");
    }
    taught.learn_litany();
    let text = ron::to_string(&taught).unwrap();
    assert_eq!(
        ron::from_str::<varif_core::Character>(&text).unwrap(),
        taught
    );
}

// ---- the two halves of a rite ---------------------------------------------------

const A: ActorKey = ActorKey(1);
const B: ActorKey = ActorKey(2);
const S: ActorKey = ActorKey(9);

/// Someone who speaks the rite as surely as anyone can: 95 in 100.
fn kraiark(key: ActorKey, x: i32) -> Combatant {
    let mut f = Combatant::new(key, Side::PARTY, Cell::new(x, 4));
    f.rites = RiteLore {
        litany: true,
        names: vec![mahni(), MobId::new("whyndigo")],
        yhlgori: 6,
        kraiark: true,
        skill: 0,
    };
    f
}

fn spirit(x: i32, id: &str) -> Combatant {
    Combatant::from_mob(
        S,
        FOES,
        Cell::new(x, 4),
        varif_core::mob(&MobId::new(id)).unwrap(),
    )
}

fn rite() -> Order {
    Order::Rite { target: S }
}

fn play(fight: &mut Fight, plans: &[(ActorKey, Plan)]) -> Vec<CombatEvent> {
    fight
        .resolve_round(&plans.iter().cloned().collect())
        .unwrap()
}

/// How each rite of a round went, in order.
fn spoken(events: &[CombatEvent]) -> Vec<(ActorKey, RiteHalf, bool)> {
    events
        .iter()
        .filter_map(|e| match e {
            CombatEvent::RiteResolved {
                actor,
                half,
                correct,
                ..
            } => Some((*actor, *half, *correct)),
            _ => None,
        })
        .collect()
}

/// The first of 200 seeds whose opening round, with these fighters and
/// plans, goes the way `wanted` says.
fn opening(
    fighters: &[Combatant],
    plans: &[(ActorKey, Plan)],
    wanted: impl Fn(&[CombatEvent]) -> bool,
) -> (Fight, Vec<CombatEvent>) {
    (0..200)
        .find_map(|seed| {
            let mut fight = Fight::new(0, seed, FightGrid::open(12, 9), fighters.to_vec());
            let events = play(&mut fight, plans);
            wanted(&events).then_some((fight, events))
        })
        .expect("one of 200 seeds goes this way")
}

fn hold() -> Plan {
    Plan::of([Order::Hold])
}

/// The naming taken in the opening round, by `A`.
fn named(fighters: &[Combatant]) -> Fight {
    let (fight, events) = opening(fighters, &[(A, Plan::of([rite()])), (S, hold())], |e| {
        spoken(e) == [(A, RiteHalf::Naming, true)]
    });
    assert!(events.contains(&CombatEvent::Bound {
        actor: S,
        by: A,
        rounds: BOUND_ROUNDS
    }));
    fight
}

#[test]
fn both_halves_in_one_round_banish_a_spirit_at_full_health() {
    let (fight, events) = opening(
        &[kraiark(A, 3), spirit(4, "mahni")],
        &[(A, Plan::of([rite(), rite()])), (S, hold())],
        |e| spoken(e) == [(A, RiteHalf::Naming, true), (A, RiteHalf::Reversal, true)],
    );
    let s = fight.fighter(S).unwrap();
    assert_eq!((s.standing, s.banished), (Standing::Downed, true));
    assert!(s.wounds.is_empty(), "no blow brought it down");
    let count = |wanted: &CombatEvent| events.iter().filter(|e| *e == wanted).count();
    assert_eq!(count(&CombatEvent::Downed { actor: S }), 1);
    assert_eq!(count(&CombatEvent::Banished { actor: S }), 1);
}

#[test]
fn the_naming_holds_a_spirit_to_its_speaker_until_the_end_of_the_next_round() {
    let mut fight = named(&[kraiark(A, 3), kraiark(B, 5), spirit(4, "mahni")]);
    // The field has a way out, and the spirit is told to take it.
    fight.grid.exits.insert(Cell::new(4, 5));
    let at_b = Order::Attack {
        target: B,
        heavy: false,
    };
    let mut fleeing = fight.clone();
    let events = play(&mut fleeing, &[(S, Plan::of([Order::Flee]))]);
    assert_eq!(fleeing.fighter(S).unwrap().standing, Standing::Up);
    assert!(events.contains(&CombatEvent::Unbound { actor: S }));
    // Free again, it can go.
    play(&mut fleeing, &[(S, Plan::of([Order::Flee]))]);
    assert_eq!(fleeing.fighter(S).unwrap().standing, Standing::Fled);

    // Told to strike someone else, it strikes the speaker.
    let events = play(&mut fight, &[(S, Plan::of([at_b; 3]))]);
    let struck: Vec<ActorKey> = events
        .iter()
        .filter_map(|e| match e {
            CombatEvent::AttackResolved { target, .. } => Some(*target),
            _ => None,
        })
        .collect();
    assert_eq!(struck, [A, A, A]);
    let events = play(&mut fight, &[(S, Plan::of([at_b]))]);
    assert!(events
        .iter()
        .any(|e| matches!(e, CombatEvent::AttackResolved { target: B, .. })));
}

/// A strike already on its way at someone else when the naming takes does
/// not land.
#[test]
fn a_strike_begun_before_the_naming_stops_at_anyone_else() {
    let at_b = Order::Attack {
        target: B,
        heavy: true,
    };
    let (_, events) = opening(
        &[kraiark(A, 3), kraiark(B, 5), spirit(4, "mahni")],
        &[
            (A, Plan::of([rite()])),
            (S, Plan::of([Order::Hold, Order::Hold, at_b])),
        ],
        |e| spoken(e) == [(A, RiteHalf::Naming, true)],
    );
    assert!(events.contains(&CombatEvent::StrikeWhiffed {
        attacker: S,
        target: B,
        reason: WhiffReason::Bound
    }));
}

/// Its planner knows it is held: it goes for the speaker, even broken or
/// in daylight.
#[test]
fn a_bound_spirit_plans_against_its_speaker_alone() {
    let mut fight = named(&[kraiark(A, 2), kraiark(B, 5), spirit(4, "mahni")]);
    fight.grid.exits.insert(Cell::new(0, 0));
    fight.ai.daylight = true;
    fight.ai.broken.insert(S);
    let planned = plan_side(&fight, FOES).orders();
    let targets: Vec<ActorKey> = planned[&S]
        .orders
        .iter()
        .filter_map(Order::target)
        .collect();
    assert!(!targets.is_empty() && targets.iter().all(|t| *t == A));
    fight.fighters.get_mut(&S).unwrap().bound = None;
    assert_eq!(plan_side(&fight, FOES).orders()[&S].orders, [Order::Flee]);
}

#[test]
fn the_binding_ends_when_the_speaker_falls() {
    let mut a = kraiark(A, 3);
    a.resilience = 1;
    // Fewer than 95 in 100 now, which only means more seeds are tried.
    let mut fight = named(&[a, kraiark(B, 5), spirit(4, "mahni")]);
    let at_a = Order::Attack {
        target: A,
        heavy: false,
    };
    for _ in 0..20 {
        // Held for as long as the speaker stands.
        if let Some(bound) = &mut fight.fighters.get_mut(&S).unwrap().bound {
            bound.rounds = BOUND_ROUNDS;
        }
        let events = play(&mut fight, &[(S, Plan::of([at_a]))]);
        if !fight.fighter(A).unwrap().is_up() {
            assert!(events.contains(&CombatEvent::Unbound { actor: S }));
            assert_eq!(fight.fighter(S).unwrap().bound, None);
            return;
        }
        assert!(fight.fighter(S).unwrap().bound.is_some());
    }
    panic!("twenty strikes never landed");
}

#[test]
fn a_second_speaker_cannot_finish_the_first_ones_naming() {
    let fight = named(&[kraiark(A, 3), kraiark(B, 5), spirit(4, "mahni")]);
    let mut second = fight.clone();
    let events = play(&mut second, &[(B, Plan::of([rite()])), (S, hold())]);
    // At 95 in 100 this seed's rite is correct, and does nothing.
    assert_eq!(spoken(&events), [(B, RiteHalf::Naming, true)]);
    assert!(events.contains(&CombatEvent::RiteUnmoved {
        actor: B,
        target: S,
        why: RiteUnmoved::HeldByAnother
    }));
    assert!(second.fighter(S).unwrap().is_up());

    // Named by both at once, it answers to one of them.
    let (both, _) = opening(
        &[kraiark(A, 3), kraiark(B, 5), spirit(4, "mahni")],
        &[
            (A, Plan::of([rite()])),
            (B, Plan::of([rite()])),
            (S, hold()),
        ],
        |e| spoken(e).iter().all(|(_, _, correct)| *correct),
    );
    assert_eq!(both.fighter(S).unwrap().bound.unwrap().by, A);
}

/// A daemon answers only to a Kraiark, and only once its body is under a
/// quarter of its health; then it ends like any spirit.
#[test]
fn a_daemon_answers_only_a_kraiark_and_only_once_its_body_fails() {
    let max = spirit(4, "whyndigo").max_health;
    for (case, office, health, why) in [
        ("whole", true, max, Some(RiteUnmoved::BodyTooStrong)),
        (
            "at a quarter",
            true,
            max.div_ceil(4),
            Some(RiteUnmoved::BodyTooStrong),
        ),
        (
            "no Kraiark",
            false,
            max / 4 - 1,
            Some(RiteUnmoved::NeedsKraiark),
        ),
        ("failing", true, max / 4 - 1, None),
    ] {
        let mut a = kraiark(A, 3);
        a.rites.kraiark = office;
        let mut s = spirit(4, "whyndigo");
        s.health = health;
        let (fight, events) = opening(
            &[a, s],
            &[(A, Plan::of([rite(), rite()])), (S, hold())],
            |e| spoken(e).iter().all(|(_, _, correct)| *correct),
        );
        let s = fight.fighter(S).unwrap();
        assert_eq!(s.banished, why.is_none(), "{case}");
        let unmoved = events.iter().find_map(|e| match e {
            CombatEvent::RiteUnmoved { why, .. } => Some(*why),
            _ => None,
        });
        assert_eq!(unmoved, why, "{case}");
    }
}

/// A mistake in either half starts a haunt, and sending that spirit back
/// before the fight ends clears it.
#[test]
fn a_mistake_in_either_half_haunts_until_that_spirit_is_sent_back() {
    let mut seen = [false; 2];
    for seed in 0..60 {
        let mut world = shipped_world();
        let player = world.player_id().unwrap();
        sheet_mut(&mut world, player).learn_litany();
        let (me, spirit) = meet_a_wraith(&mut world);
        world.fight.as_mut().unwrap().fight.seed = seed;
        let (mut naming, mut reversal) = (0, 0);
        for _ in 0..12 {
            let Some(active) = world.fight.as_mut() else {
                break;
            };
            // Kept on their feet, so that the rite can be tried again.
            active.fight.fighters.get_mut(&me).unwrap().resilience = 100;
            let events = world.apply(speak(me, spirit)).unwrap();
            for event in &events {
                if let Event::FightRound { events, .. } = event {
                    for (_, half, correct) in spoken(events) {
                        match (half, correct) {
                            (RiteHalf::Naming, false) => naming += 1,
                            (RiteHalf::Reversal, false) => reversal += 1,
                            _ => {}
                        }
                    }
                }
            }
            if world.fight.is_some() {
                let haunts = usize::from(naming + reversal > 0);
                assert_eq!(world.haunts.len(), haunts, "seed {seed}");
                assert!(world
                    .haunts
                    .iter()
                    .all(|h| h.source == HauntSource::IncorrectRite));
            } else if events
                .iter()
                .any(|e| matches!(e, Event::SpiritBanished { .. } | Event::HauntEnded { .. }))
            {
                assert!(world.haunts.is_empty(), "seed {seed}");
                seen[0] |= naming > 0 && reversal == 0;
                seen[1] |= reversal > 0 && naming == 0;
            }
        }
        if seen == [true; 2] {
            return;
        }
    }
    panic!("not every mistake was seen: {seen:?}");
}

/// A fight saved before the naming was built loads with nobody held, and
/// one saved with a spirit held comes back the same.
#[test]
fn a_bound_spirit_survives_a_save() {
    let fight = named(&[kraiark(A, 3), spirit(4, "mahni")]);
    let text = ron::to_string(&fight).unwrap();
    assert_eq!(ron::from_str::<Fight>(&text).unwrap(), fight);
    let free = ron::to_string(&spirit(4, "mahni")).unwrap();
    assert!(!free.contains("bound"));
    assert_eq!(ron::from_str::<Combatant>(&free).unwrap().bound, None);
}

// ---- choosing a rite ------------------------------------------------------------

/// What `key` on the party's side means to do.
fn planned(fight: &Fight, key: ActorKey) -> (ReasonTag, Vec<Order>) {
    let mut plans = plan_side(fight, Side::PARTY).plans;
    let plan = plans.remove(&key).unwrap();
    (plan.reason, plan.plan.orders)
}

fn open_field(fighters: Vec<Combatant>) -> Fight {
    Fight::new(0, 1, FightGrid::open(12, 9), fighters)
}

#[test]
fn a_fighter_chooses_a_rite_only_at_good_odds() {
    let near = |change: &dyn Fn(&mut Combatant)| {
        let mut a = kraiark(A, 3);
        change(&mut a);
        let fight = open_field(vec![a, spirit(5, "mahni")]);
        let odds = fight.fighters[&A].rite_odds(&fight.fighters[&S]);
        (odds.map(|o| o.chance), planned(&fight, A))
    };
    assert_eq!(near(&|_| {}).1, (ReasonTag::Rite, vec![rite(), rite()]));
    // The litany, the name and Yhlgori, and no will behind them: just enough.
    let (odds, (reason, _)) = near(&|f| {
        f.rites.kraiark = false;
        f.resilience = 1;
        f.fatigue = 1;
    });
    assert_eq!((odds, reason), (Some(RITE_ODDS_TO_TRY), ReasonTag::Rite));
    // One point under.
    let (odds, (reason, _)) = near(&|f| {
        f.rites.yhlgori = 0;
        f.resilience = 90;
        f.fatigue = 90;
        f.rites.names = vec![mahni()];
    });
    assert_eq!(odds, Some(RITE_ODDS_TO_TRY - 1));
    assert_ne!(reason, ReasonTag::Rite);
    // Nobody without the litany tries, whatever else they know.
    let (odds, (_, orders)) = near(&|f| f.rites.litany = false);
    assert_eq!(odds, None);
    assert!(!orders.iter().any(|o| matches!(o, Order::Rite { .. })));

    // Out of reach, they close in first.
    let far = open_field(vec![kraiark(A, 0), spirit(9, "mahni")]);
    let (reason, orders) = planned(&far, A);
    assert_eq!(reason, ReasonTag::Rite);
    assert!(matches!(orders[0], Order::MoveToActor { target: S, .. }));
    assert_eq!(orders[1..], [rite(), rite()]);
    // Flesh gets no rite, nor a daemon whose body is whole.
    for foe in [
        Combatant::new(S, FOES, Cell::new(5, 4)),
        spirit(5, "whyndigo"),
    ] {
        let fight = open_field(vec![kraiark(A, 3), foe]);
        assert_ne!(planned(&fight, A).0, ReasonTag::Rite);
    }
}

#[test]
fn a_speaker_finishes_their_own_naming_and_leaves_anothers_alone() {
    let mut fight = named(&[kraiark(A, 3), kraiark(B, 5), spirit(4, "mahni")]);
    // Worn down to poor odds, the one who holds it still finishes.
    let a = fight.fighters.get_mut(&A).unwrap();
    a.rites.names.clear();
    a.rites.yhlgori = 0;
    assert!(a.rite_odds(&spirit(4, "mahni")).unwrap().chance < RITE_ODDS_TO_TRY);
    assert_eq!(planned(&fight, A), (ReasonTag::Rite, vec![rite(), rite()]));
    assert_ne!(planned(&fight, B).0, ReasonTag::Rite);

    // It comes before a nearer spirit.
    let other = ActorKey(10);
    let mut nearer = spirit(3, "mahni");
    nearer.key = other;
    nearer.cell = Cell::new(3, 5);
    fight.fighters.insert(other, nearer);
    fight.fighters.get_mut(&S).unwrap().cell = Cell::new(5, 4);
    assert_eq!(planned(&fight, A).1[0], rite());
    // The second speaker takes the one that is left.
    assert_eq!(
        planned(&fight, B).1.last(),
        Some(&Order::Rite { target: other })
    );

    // Two speakers and one spirit: one speaks.
    let fight = open_field(vec![kraiark(A, 3), kraiark(B, 5), spirit(4, "mahni")]);
    let speakers = plan_side(&fight, Side::PARTY)
        .reasons()
        .values()
        .filter(|r| **r == ReasonTag::Rite)
        .count();
    assert_eq!(speakers, 1);
}

/// Jhonnohj beside the player, and a wraith near.
fn jhonnohj_and_a_wraith() -> World {
    let mut world = shipped_world();
    let jhonnohj = beside_the_party(&mut world, "jhonnohj");
    world
        .apply(Command::Debug(DebugCommand::JoinParty { person: jhonnohj }))
        .unwrap();
    meet_a_wraith(&mut world);
    world
}

fn rites_in(events: &[Event]) -> usize {
    events
        .iter()
        .filter_map(|e| match e {
            Event::FightRound { events, .. } => Some(spoken(events).len()),
            _ => None,
        })
        .sum()
}

#[test]
fn a_kraiark_in_the_party_banishes_a_wraith_when_the_fight_plays_itself() {
    let mut world = jhonnohj_and_a_wraith();
    let events = world.apply(Command::AutoResolve).unwrap();
    assert!(world.fight.is_none());
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::SpiritBanished { mob, .. } if *mob == mahni())));

    // The player does not know the litany, and alone never tries.
    let mut alone = shipped_world();
    meet_a_wraith(&mut alone);
    let events = alone.apply(Command::AutoResolve).unwrap();
    assert_eq!(rites_in(&events), 0);
}

/// While the player gives the orders, a companion does only what they are
/// told: with no plan they hold.
#[test]
fn a_companion_speaks_no_rite_the_player_did_not_order() {
    let mut world = jhonnohj_and_a_wraith();
    let events = world
        .apply(Command::SubmitPlans {
            plans: BTreeMap::new(),
        })
        .unwrap();
    assert_eq!(rites_in(&events), 0);
}
