//! Weapons: who carries one, and what each is worth in a fight.

use std::collections::{BTreeMap, BTreeSet};
use varif_core::arms::{arms, tiers_of};
use varif_core::combat::{ActorKey, CombatEvent, Order, Plan, WeaponClass};
use varif_core::sandbox::stand_before;
use varif_core::{
    load_world_with, trade_book, Command, CommandError, DebugCommand, EquipSlot, Equipped, Event,
    Item, PersonId, Rarity, RobberChoice, World,
};

mod common;

fn world() -> World {
    let factions = include_str!("../../../data/factions.ron");
    let mut world = load_world_with(common::FIRST_LEG, Some(factions), &common::people()).unwrap();
    common::without_encounters(&mut world);
    world
}

fn weapon(key: &str) -> Item {
    trade_book().good(key).unwrap().item.clone()
}

fn in_hand(world: &World, id: PersonId) -> Option<String> {
    let sheet = world.person(id)?.sheet.as_ref()?;
    Some(sheet.in_slot(EquipSlot::MainHand)?.name.clone())
}

/// Opens a fight with `key` and returns them.
fn fight(world: &mut World, key: &str) -> PersonId {
    let id = world.person_by_key(key).unwrap();
    stand_before(world, id);
    world.apply(Command::BeginFight { person: id }).unwrap();
    id
}

/// The kind of weapon someone holds, and its tier.
fn kind_in_hand(world: &World, id: PersonId) -> Option<(&'static str, Rarity)> {
    let sheet = world.person(id)?.sheet.as_ref()?;
    let good = trade_book().good_of(sheet.in_slot(EquipSlot::MainHand)?)?;
    Some((good.arm.as_deref()?, good.item.rarity))
}

/// That a rarer tier hits harder, lasts longer and costs more is for
/// `Arms::problems` to say.
#[test]
fn nine_kinds_come_in_four_tiers_and_niaviopti_stands_alone() {
    assert_eq!(arms().problems(&world()), Vec::<String>::new());
    let book = trade_book();
    let weapons = book.goods.iter().filter_map(|good| good.item.weapon());
    let classes: BTreeSet<_> = weapons.map(|weapon| weapon.class).collect();
    assert_eq!(classes, BTreeSet::from(WeaponClass::ALL));

    let stalls = |key: &str| {
        let stocks = book.merchants.iter().filter_map(|m| m.stock.get(key));
        stocks.filter(|held| **held > 0).count()
    };
    for kind in [
        "dagger",
        "sword",
        "saber",
        "spear",
        "pike",
        "axe",
        "short-bow",
        "long-bow",
        "club",
    ] {
        let tiers = tiers_of(kind);
        let rarities: Vec<_> = tiers.iter().map(|good| good.item.rarity).collect();
        assert_eq!(rarities, Rarity::ALL[..4], "{kind}");
        let sold: Vec<_> = tiers[1..].iter().map(|good| stalls(&good.key)).collect();
        assert!(sold.is_sorted_by(|a, b| a >= b), "{kind}: {sold:?}");
    }

    let niaviopti = book.good("niaviopti").unwrap();
    assert_eq!(niaviopti.item.rarity, Rarity::Mythic);
    assert_eq!((&niaviopti.arm, stalls("niaviopti")), (&None, 0));
    let least = |item: &Item| item.weapon().unwrap().min;
    let best = tiers_of("saber")[3];
    assert!(least(&niaviopti.item) > least(&best.item));
}

/// People take up arms by their calling when a fight begins, wear them from
/// then on, and have the same ones every time.
#[test]
fn a_foe_takes_up_the_arms_of_their_calling() {
    for (key, wanted) in [
        (
            "guard-yhlgrym-shentzlia-ceyt",
            vec!["spear", "pike", "sword"],
        ),
        ("jhonnohj", vec!["dagger"]),
        ("bren", vec!["staff", "axe"]),
        ("mael", vec![]),
    ] {
        let mut first = world();
        let id = fight(&mut first, key);
        let held = kind_in_hand(&first, id);
        match held {
            Some((kind, _)) => assert!(wanted.contains(&kind), "{key}: {kind}"),
            None => assert!(wanted.is_empty(), "{key} is unarmed"),
        }
        let active = first.fight.as_ref().unwrap();
        let fighter = active.fight.fighter(ActorKey::person(key)).unwrap();
        assert_eq!(fighter.weapon.max > 4, held.is_some(), "{key}");
        let mut again = world();
        let id = fight(&mut again, key);
        assert_eq!(kind_in_hand(&again, id), held, "{key}");
    }
}

#[test]
fn robbers_come_armed() {
    let mut world = world();
    let place = world.find_place("falls").unwrap();
    let go = DebugCommand::Teleport { place, site: None };
    world.apply(Command::Debug(go)).unwrap();
    let to = world.find_place("yhlgrym").unwrap();
    let walked = varif_core::Distance::ZERO;
    world.apply(Command::WalkRoad { to, walked }).unwrap();
    let robbers = Command::Debug(DebugCommand::MeetRobbers);
    world.apply(robbers).unwrap();
    let band = world.holdup.as_ref().unwrap().people.clone();
    let fight = Command::AnswerRobbers(RobberChoice::Fight);
    world.apply(fight).unwrap();
    assert!(band.iter().all(|id| in_hand(&world, *id).is_some()));
}

/// A companion brings a weapon the first time they join, and not each time.
#[test]
fn a_recruit_brings_one_weapon() {
    let mut world = world();
    let jhonnohj = world.person_by_key("jhonnohj").unwrap();
    stand_before(&mut world, jhonnohj);
    let join = || Command::Debug(DebugCommand::JoinParty { person: jhonnohj });
    let leave = || Command::Debug(DebugCommand::LeaveParty { person: jhonnohj });
    world.apply(join()).unwrap();
    assert_eq!(kind_in_hand(&world, jhonnohj).unwrap().0, "dagger");
    let slot = EquipSlot::MainHand;
    let who = Some(jhonnohj);
    world.apply(Command::Unequip { slot, who }).unwrap();
    world.apply(leave()).unwrap();
    world.apply(join()).unwrap();
    assert_eq!(in_hand(&world, jhonnohj), None);
}

/// Anyone in the party can wear what any of them carries.
#[test]
fn a_companion_wears_from_the_party_s_packs() {
    let mut world = world();
    let donold = world.person_by_key("donold").unwrap();
    let player = world.player_id().unwrap();
    let slot = EquipSlot::MainHand;
    let sheet = world.people[player.index()].sheet.as_mut().unwrap();
    sheet.carry(weapon("long-bow"));
    let bow = |who| Command::Equip {
        item: "Long Bow".into(),
        slot,
        who,
    };
    let taken = CommandError::SlotTaken(slot);
    assert_eq!(world.apply(bow(Some(donold))), Err(taken));
    let who = Some(donold);
    world.apply(Command::Unequip { slot, who }).unwrap();
    world.apply(bow(who)).unwrap();
    assert_eq!(in_hand(&world, donold).as_deref(), Some("Long Bow"));
    assert!(world
        .party_pack()
        .iter()
        .all(|line| line.name != "Long Bow"));
    let stranger = world.person_by_key("bren").unwrap();
    let refused = CommandError::NotInParty(stranger);
    assert_eq!(world.apply(bow(Some(stranger))), Err(refused));
}

/// Weapons from before they wore become today's, fresh; today's keep their
/// wear.
#[test]
fn an_old_save_s_weapons_become_today_s() {
    let mut world = world();
    let player = world.player_id().unwrap();
    let sheet = world.people[player.index()].sheet.as_mut().unwrap();
    // The staff once had no numbers, and nothing had more than one use.
    let mut staff = sheet.equipped.remove(0).item;
    staff.effects.clear();
    let sword = Item {
        durability: 1,
        ..weapon("sword")
    };
    let hatchets = Item {
        name: "Hatchet".into(),
        count: 2,
        ..sword.clone()
    };
    sheet.inventory = vec![staff, sword.clone(), hatchets];
    let packs = |text: &str| {
        let read = World::from_ron(text).unwrap();
        read.player()
            .unwrap()
            .sheet
            .as_ref()
            .unwrap()
            .inventory
            .clone()
    };
    let text = world.to_ron().unwrap();
    assert_eq!(packs(&text)[1], sword);
    let old = text.replace("weapons_wear: true", "weapons_wear: false");
    assert_ne!(old, text);
    let axes = Item {
        count: 2,
        ..weapon("crude-axe")
    };
    assert_eq!(packs(&old), [weapon("staff"), weapon("sword"), axes]);
}

/// Each hit takes one off the weapon in hand, and at none it does half the
/// damage.
#[test]
fn a_weapon_wears_out_with_its_hits() {
    let mut world = world();
    let player = world.player_id().unwrap();
    let sheet = world.people[player.index()].sheet.as_mut().unwrap();
    let slot = EquipSlot::MainHand;
    let item = Item {
        durability: 2,
        ..weapon("sword")
    };
    sheet.equipped = vec![Equipped { slot, item }];
    fight(&mut world, "bren");
    let active = world.fight.as_mut().unwrap();
    let foe = ActorKey::person("bren");
    active.fight.fighters.get_mut(&foe).unwrap().health = 900;
    let me = *active
        .people
        .iter()
        .find(|(_, id)| **id == player)
        .unwrap()
        .0;
    let strike = [
        Order::MoveToActor {
            target: foe,
            band: varif_core::combat::RangeBand::Engaged,
        },
        Order::Attack {
            target: foe,
            heavy: false,
        },
    ];
    let mut hits = 0;
    let mut worn_out_at = Vec::new();
    while hits < 4 {
        let active = world.fight.as_mut().expect("the fight goes on");
        active.fight.fighters.get_mut(&me).unwrap().health = 100;
        let plans = BTreeMap::from([(me, Plan::of(strike))]);
        let events = world.apply(Command::SubmitPlans { plans }).unwrap();
        let rounds = events.iter().filter_map(|event| match event {
            Event::FightRound { events, .. } => Some(events),
            _ => None,
        });
        for event in rounds.flatten() {
            match event {
                CombatEvent::AttackResolved { attacker, hit, .. } => {
                    hits += u32::from(*hit && *attacker == me);
                }
                CombatEvent::WeaponWornOut { actor } if *actor == me => worn_out_at.push(hits),
                _ => {}
            }
        }
        let sheet = world.player().unwrap().sheet.as_ref().unwrap();
        let left = sheet.in_slot(slot).unwrap().durability;
        assert_eq!(left, 2u32.saturating_sub(hits));
    }
    assert_eq!(worn_out_at, [2]);
    let sheet = world.player().unwrap().sheet.as_ref().unwrap();
    let words = sheet.in_slot(slot).unwrap().weapon_words().unwrap();
    assert_eq!(words, "Common. Blade, 5 to 10 damage. Worn out");
}

/// Alike weapons are one line of the packs whatever their wear: the soundest
/// is the one taken up, and the most worn the one left behind.
#[test]
fn the_soundest_is_taken_up_and_the_most_worn_left_behind() {
    let mut world = world();
    let player = world.player_id().unwrap();
    let sheet = world.people[player.index()].sheet.as_mut().unwrap();
    sheet.equipped.clear();
    for durability in [30, 90, 60] {
        sheet.carry(Item {
            durability,
            ..weapon("sword")
        });
    }
    let pack = world.party_pack();
    let line = pack.iter().find(|line| line.name == "Sword").unwrap();
    assert_eq!(line.count, 3);
    let words = line.weapon.as_deref().unwrap();
    assert!(words.ends_with("90 of 120 hits left"), "{words}");
    let item = || "Sword".to_string();
    let slot = EquipSlot::MainHand;
    let equip = Command::Equip {
        item: item(),
        slot,
        who: None,
    };
    world.apply(equip).unwrap();
    let drop = Command::Drop {
        item: item(),
        count: 1,
    };
    world.apply(drop).unwrap();
    let sheet = world.player().unwrap().sheet.as_ref().unwrap();
    assert_eq!(sheet.in_slot(slot).unwrap().durability, 90);
    let packed = sheet.inventory.iter().filter(|item| item.name == "Sword");
    assert_eq!(packed.map(|item| item.durability).collect::<Vec<_>>(), [60]);
}
