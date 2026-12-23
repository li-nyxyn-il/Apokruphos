//! Those whose kin or lord the player murdered: the only people who may kill
//! the player in an ordinary game, who say so first, and what stops them.

use varif_core::combat::{Fate, FightCause, Outcome, Standing, FOES};
use varif_core::vengeance::THEY_MEAN_TO_KILL;
use varif_core::{
    load_world_with, stand_before, Command, CommandError, CrimeStatus, DebugCommand, Event,
    FactionId, Item, ItemType, PersonId, World,
};

mod common;

const FACTIONS: &str = include_str!("../../../data/factions.ron");
/// Two of the Line of Audsen. The second is the head of nothing.
const AVENGER: &str = "aetras-audsen";
const KIN: &str = "krystina-audsen";

fn start() -> World {
    let mut world = load_world_with(common::FIRST_LEG, Some(FACTIONS), &common::people()).unwrap();
    common::without_encounters(&mut world);
    world
}

fn person(world: &World, key: &str) -> PersonId {
    world.person_by_key(key).unwrap()
}

fn murder(world: &mut World, key: &str) {
    let (person, by) = (person(world, key), world.player_id());
    world.apply(Command::Kill { person, by }).unwrap();
}

/// Too hostile to talk, they open the fight themselves.
fn they_attack(world: &mut World, key: &str) -> Vec<Event> {
    let person = person(world, key);
    let set = Command::SetAttitude { person, index: 0 };
    world.apply(set).unwrap();
    stand_before(world, person);
    let events = world.apply(Command::Interact { person }).unwrap();
    let cause = &world.fight.as_ref().unwrap().cause;
    assert!(matches!(cause, FightCause::TooHostileToTalk { .. }));
    events
}

fn give_gold(world: &mut World, count: u32) {
    let player = world.player_id().unwrap();
    let sheet = world.people[player.index()].sheet.as_mut().unwrap();
    sheet.carry(Item::supply(ItemType::Gold, count));
}

/// How the fight ends for the player over `draws` fights the party has all
/// but lost: killed, held or neither.
fn fates(world: &World, draws: u64, fallen: Standing) -> [u32; 3] {
    let player = world.player_id().unwrap();
    let mut tally = [0; 3];
    for seed in 0..draws {
        let mut world = world.clone();
        let active = world.fight.as_mut().unwrap();
        active.fight.seed = seed;
        for (key, id) in &active.people {
            if world.people[id.index()].in_party {
                active.fight.fighters.get_mut(key).unwrap().standing = fallen;
            }
        }
        let events = world.apply(Command::AutoResolve).unwrap();
        let lost = |e: &Event| matches!(e, Event::FightEnded { outcome, .. } if *outcome == Outcome::Won(FOES));
        assert!(events.iter().any(lost), "the party loses");
        let end = match (world.person(player).unwrap().dead, world.is_held()) {
            (true, _) => 0,
            (_, true) => 1,
            _ => 2,
        };
        tally[end] += 1;
    }
    tally
}

/// Usually they capture. They may kill, with perilous roads off.
#[test]
fn kin_of_the_murdered_may_kill_the_player() {
    let mut world = start();
    assert!(!world.perilous_roads);
    murder(&mut world, KIN);
    they_attack(&mut world, AVENGER);
    let [killed, held, let_go] = fates(&world, 400, Standing::Downed);
    assert!((30..=90).contains(&killed), "{killed} of 400");
    assert!(held > 240 && let_go > 0, "{held} held, {let_go} let go");
}

/// One who yields to them is never killed.
#[test]
fn yielding_saves_the_player() {
    let mut world = start();
    murder(&mut world, KIN);
    they_attack(&mut world, AVENGER);
    let [killed, held, _] = fates(&world, 400, Standing::Yielded);
    assert_eq!(killed, 0);
    assert!(held > 0);
}

#[test]
fn nobody_else_kills_or_warns() {
    let mut world = start();
    // Their own kin are all alive.
    they_attack(&mut world, AVENGER);
    assert!(!world.they_mean_to_kill() && world.kill_warning().is_none());
    assert_eq!(
        world.apply(Command::PayBloodPrice),
        Err(CommandError::NoBloodPrice)
    );
    assert_eq!(fates(&world, 400, Standing::Downed)[0], 0);

    // A neighbour of the murdered is no kin.
    let mut world = start();
    murder(&mut world, KIN);
    let stranger = person(&world, "stablehand-maphlia-leukes");
    assert!(world.murders_held_by(stranger).is_empty());
    let guard = person(&world, "guard-sthepenhall-maphlia-eleyna");
    assert!(
        world.murders_held_by(guard).is_empty(),
        "guards answer for the law"
    );
}

/// The lord of a county is avenged by its people, who are no kin.
#[test]
fn a_lord_is_avenged_by_their_people() {
    let mut world = start();
    let county = FactionId::new("county-sthepenhall");
    let one = person(&world, "stablehand-maphlia-leukes");
    let sheet = world.people[one.index()].sheet.as_mut().unwrap();
    if !sheet.belongs_to(&county) {
        sheet.secondary.push(county.clone());
    }
    let lord = world.head_of(&county).expect("the county has a head");
    assert!(world.murders_held_by(one).is_empty());
    let by = world.player_id();
    world.apply(Command::Kill { person: lord, by }).unwrap();
    assert!(!world.murders_held_by(one).is_empty());
    // It stays so when somebody else has the seat.
    let minutes = 11 * varif_core::MINUTES_PER_DAY;
    let on = DebugCommand::AdvanceMinutes { minutes };
    world.apply(Command::Debug(on)).unwrap();
    assert!(!world.murders_held_by(one).is_empty());
    // No price is enough for a lord.
    they_attack(&mut world, "stablehand-maphlia-leukes");
    assert_eq!(world.kill_warning().as_deref(), Some(THEY_MEAN_TO_KILL));
    assert_eq!(
        world.apply(Command::PayBloodPrice),
        Err(CommandError::NoBloodPrice)
    );
}

/// The warning stands until the first round is played, and is in the line
/// that says a fight begins.
#[test]
fn they_say_so_before_the_first_blow() {
    let mut world = start();
    murder(&mut world, KIN);
    let events = they_attack(&mut world, AVENGER);
    let lines = events
        .iter()
        .map(|e| varif_core::text::event_line(&world, e));
    assert!(lines
        .into_iter()
        .any(|line| line.contains(THEY_MEAN_TO_KILL)));
    assert!(world.they_mean_to_kill());
    let plans = Default::default();
    world.apply(Command::SubmitPlans { plans }).unwrap();
    assert!(world.fight.is_some() && !world.they_mean_to_kill());
    assert_eq!(
        world.apply(Command::PayBloodPrice),
        Err(CommandError::NoBloodPrice)
    );
}

#[test]
fn the_blood_price_ends_the_fight_and_the_grievance() {
    let mut world = start();
    murder(&mut world, KIN);
    they_attack(&mut world, AVENGER);
    let price = world.kin_price().unwrap();
    assert!(price >= 2 * ItemType::Gold.coin_value().unwrap());
    let before = world.clone();
    if world.party_purse() < price {
        assert_eq!(
            world.apply(Command::PayBloodPrice),
            Err(CommandError::CannotAfford)
        );
        assert_eq!(world, before);
        give_gold(&mut world, 10);
    }
    let purse = world.party_purse();
    let mode = world.fight.as_ref().unwrap().resume_mode;
    world.apply(Command::PayBloodPrice).unwrap();
    assert_eq!(world.party_purse(), purse - price);
    assert!(world.fight.is_none() && world.time_mode == mode);
    let kin = person(&world, KIN);
    let of_kin = world.crimes.iter().filter(|c| c.victim == Some(kin));
    let mut murders = of_kin.filter(|c| c.kind == "murder").peekable();
    assert!(murders.peek().is_some());
    assert!(murders.all(|c| c.status == CrimeStatus::Paid));
    let avenger = person(&world, AVENGER);
    assert!(world.murders_held_by(avenger).is_empty());
}

/// The player who opens the fight cannot buy a way out of it. They still
/// mean to kill.
#[test]
fn no_price_buys_off_someone_the_player_attacks() {
    let mut world = start();
    murder(&mut world, KIN);
    give_gold(&mut world, 10);
    let avenger = person(&world, AVENGER);
    stand_before(&mut world, avenger);
    world
        .apply(Command::BeginFight { person: avenger })
        .unwrap();
    assert_eq!(world.kill_warning().as_deref(), Some(THEY_MEAN_TO_KILL));
    assert_eq!(
        world.apply(Command::PayBloodPrice),
        Err(CommandError::NoBloodPrice)
    );
}

/// A pardon ends it, and killing is never what they mean most.
#[test]
fn a_pardon_ends_it() {
    let mut world = start();
    murder(&mut world, KIN);
    let avenger = person(&world, AVENGER);
    for id in world.murders_held_by(avenger) {
        let status = CrimeStatus::Pardoned;
        world.apply(Command::ResolveCrime { id, status }).unwrap();
    }
    assert!(world.murders_held_by(avenger).is_empty());
    let table = varif_core::combat::DefeatTable::vengeful();
    assert_eq!(table.problem(), None);
    assert!([table.player.default, table.followers.default] == [Fate::Capture; 2]);
}
