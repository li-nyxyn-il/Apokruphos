//! Weapons: who carries one, and what each is worth in a fight.

use std::collections::BTreeSet;
use varif_core::arms::arms;
use varif_core::combat::{ActorKey, WeaponClass};
use varif_core::sandbox::stand_before;
use varif_core::{
    load_world_with, trade_book, Command, CommandError, DebugCommand, EquipSlot, Item, PersonId,
    RobberChoice, World,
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

#[test]
fn the_real_weapons_have_no_problems_and_every_kind_is_there() {
    assert_eq!(arms().problems(&world()), Vec::<String>::new());
    let weapons = trade_book().goods.iter().filter_map(|g| g.item.weapon());
    let kinds: BTreeSet<_> = weapons.map(|weapon| weapon.class).collect();
    assert_eq!(kinds, BTreeSet::from(WeaponClass::ALL));
}

/// People take up arms by their calling when a fight begins, wear them from
/// then on, and have the same ones every time.
#[test]
fn a_foe_takes_up_the_arms_of_their_calling() {
    for (key, wanted) in [
        ("guard-yhlgrym-shentzlia-ceyt", vec!["War Spear", "Sword"]),
        ("jhonnohj", vec!["Dagger"]),
        ("bren", vec!["Trail Staff", "Hatchet"]),
        ("mael", vec![]),
    ] {
        let mut first = world();
        let id = fight(&mut first, key);
        let held = in_hand(&first, id);
        match &held {
            Some(held) => assert!(wanted.contains(&held.as_str()), "{key}: {held}"),
            None => assert!(wanted.is_empty(), "{key} is unarmed"),
        }
        let active = first.fight.as_ref().unwrap();
        let fighter = active.fight.fighter(ActorKey::person(key)).unwrap();
        assert_eq!(fighter.weapon.max > 4, held.is_some(), "{key}");
        let mut again = world();
        let id = fight(&mut again, key);
        assert_eq!(in_hand(&again, id), held, "{key}");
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
    assert_eq!(in_hand(&world, jhonnohj).as_deref(), Some("Dagger"));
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
    sheet.carry(weapon("war-bow"));
    let bow = |who| Command::Equip {
        item: "War Bow".into(),
        slot,
        who,
    };
    let taken = CommandError::SlotTaken(slot);
    assert_eq!(world.apply(bow(Some(donold))), Err(taken));
    let who = Some(donold);
    world.apply(Command::Unequip { slot, who }).unwrap();
    world.apply(bow(who)).unwrap();
    assert_eq!(in_hand(&world, donold).as_deref(), Some("War Bow"));
    assert!(world.party_pack().iter().all(|line| line.name != "War Bow"));
    let stranger = world.person_by_key("bren").unwrap();
    let refused = CommandError::NotInParty(stranger);
    assert_eq!(world.apply(bow(Some(stranger))), Err(refused));
}

/// The staff of a save from before weapons had numbers.
#[test]
fn an_old_trail_staff_gets_its_numbers() {
    let mut old = world();
    let player = old.player_id().unwrap();
    let sheet = old.people[player.index()].sheet.as_mut().unwrap();
    let mut staff = sheet.equipped.remove(0).item;
    staff.effects.clear();
    sheet.carry(staff);
    let read = World::from_ron(&old.to_ron().unwrap()).unwrap();
    let sheet = read.player().unwrap().sheet.as_ref().unwrap();
    let staff = sheet.inventory.iter().find(|i| i.name == "Trail Staff");
    assert_eq!(staff.unwrap().effects, weapon("staff").effects);
}
