//! Skills (levelling, R5): the ranks and their gates, what each skill does,
//! and how companions choose.

use varif_core::combat::{
    mount_hit_pct, to_hit, ActorKey, Cell, Combatant, DamageKind, RangeBand, Severity, Side,
    Weapon, WeaponClass, Wound,
};
use varif_core::fatigue::{spend, Activity};
use varif_core::rites::RiteLore;
use varif_core::text::event_line;
use varif_core::{
    load_world, rank_opens_at, Character, Command, CommandError, DebugCommand, Effect, EffectKind,
    EffectPayload, EquipSlot, Equipped, Event, GameMinutes, Item, PersonId, Skill, SkillLock,
    Terrain, TravelMode, World, MAX_RANK,
};

mod common;
use common::FIRST_LEG;

fn first_leg() -> World {
    let mut world = load_world(FIRST_LEG).expect("the first leg data should load");
    common::without_encounters(&mut world);
    world
}

fn person(world: &World, key: &str) -> PersonId {
    PersonId(world.people.iter().position(|p| p.key == key).unwrap() as u32)
}

fn sheet<'a>(world: &'a mut World, key: &str) -> &'a mut Character {
    let id = person(world, key);
    world.people[id.index()].sheet.as_mut().unwrap()
}

fn raise(world: &mut World, skill: Skill) -> Result<Vec<Event>, CommandError> {
    world.apply(Command::RaiseSkill { skill })
}

fn wielding(sheet: &mut Character, class: WeaponClass) {
    let mut item = Item::goods("A weapon", 1);
    item.slot = Some(EquipSlot::MainHand);
    item.effects.push(Effect {
        kind: EffectKind::Equipment,
        payload: EffectPayload::Weapon(Weapon {
            min: 10,
            max: 20,
            reach: RangeBand::Engaged,
            kind: DamageKind::Cut,
            class,
            hit: 0,
        }),
    });
    let slot = EquipSlot::MainHand;
    sheet.equipped = vec![Equipped { slot, item }];
}

fn fighter(sheet: &Character) -> Combatant {
    let key = ActorKey::slot(0);
    Combatant::from_sheet(key, Side(0), Cell::new(0, 0), sheet)
}

/// A night in camp, a day further along the road.
fn sleep(world: &mut World) -> Vec<Event> {
    if !world.camped {
        let to = world.find_place("falls").unwrap();
        let time = GameMinutes::from_hours(1);
        world.apply(Command::Travel { to, time }).unwrap();
        world.apply(Command::MakeCamp).unwrap();
    }
    world.apply(Command::Rest).unwrap()
}

#[test]
fn a_level_gives_one_point_and_a_point_buys_one_rank() {
    let mut world = first_leg();
    let locked = |lock| Err(CommandError::SkillLocked(lock));
    assert_eq!(raise(&mut world, Skill::Blade), locked(SkillLock::NoPoints));
    sheet(&mut world, "pylgrym").level = 3;
    assert_eq!(world.skill_points(), 2);
    let events = raise(&mut world, Skill::Blade).unwrap();
    assert_eq!(
        event_line(&world, &events[0]),
        "The Pylgrym is now at rank 1 in Blade."
    );
    raise(&mut world, Skill::Tending).unwrap();
    assert_eq!(raise(&mut world, Skill::Blade), locked(SkillLock::NoPoints));

    // However it is spent, no one holds more ranks than levels gained.
    let level = 30;
    let sheet = sheet(&mut world, "pylgrym");
    sheet.level = level;
    for skill in Skill::ALL.into_iter().cycle().take(100) {
        let _ = world.apply(Command::RaiseSkill { skill });
    }
    let player = world.player().unwrap().sheet.as_ref().unwrap();
    assert_eq!(player.skills.values().sum::<u32>(), level - 1);
    player.check().unwrap();
}

#[test]
fn the_fourth_rank_opens_at_10_and_the_fifth_at_20() {
    assert_eq!(
        (0..=6).map(rank_opens_at).collect::<Vec<_>>(),
        [None, Some(1), Some(1), Some(1), Some(10), Some(20), None]
    );
    let mut world = first_leg();
    for (level, rank, lock) in [
        (9, 3, SkillLock::TooLow { opens_at: 10 }),
        (19, 4, SkillLock::TooLow { opens_at: 20 }),
        (30, 5, SkillLock::Mastered(Skill::Bow)),
    ] {
        sheet(&mut world, "pylgrym").level = level;
        while sheet(&mut world, "pylgrym").skill(Skill::Bow) < rank {
            raise(&mut world, Skill::Bow).unwrap();
        }
        let refused = Err(CommandError::SkillLocked(lock));
        assert_eq!(raise(&mut world, Skill::Bow), refused, "level {level}");
    }
}

#[test]
fn a_weapon_skill_adds_5_a_rank_with_its_own_kind_alone() {
    let mut world = first_leg();
    let mut plain = sheet(&mut world, "pylgrym").clone();
    // The staff they set out with adds a bonus of its own.
    plain.equipped.clear();
    let foe = fighter(&plain);
    let base = to_hit(&foe, &foe, false);
    for class in WeaponClass::ALL {
        for rank in 0..=MAX_RANK {
            let mut trained = plain.clone();
            trained.skills = [(class.skill(), rank)].into();
            wielding(&mut trained, class);
            assert_eq!(to_hit(&fighter(&trained), &foe, false), base + 5 * rank);
            for other in WeaponClass::ALL.into_iter().filter(|c| *c != class) {
                wielding(&mut trained, other);
                assert_eq!(to_hit(&fighter(&trained), &foe, false), base);
            }
        }
        // Bare hands are Brawl.
        let mut trained = plain.clone();
        trained.skills = [(Skill::Brawl, 2)].into();
        trained.equipped.clear();
        assert_eq!(to_hit(&fighter(&trained), &foe, false), base + 10);
    }
}

#[test]
fn riding_keeps_blows_off_the_horse() {
    let mut world = first_leg();
    let sheet = sheet(&mut world, "pylgrym");
    for rank in 0..=MAX_RANK {
        sheet.skills = [(Skill::Riding, rank)].into();
        assert_eq!(mount_hit_pct(&fighter(sheet)), 50 - 10 * rank);
    }
}

#[test]
fn wayfaring_takes_a_tenth_off_the_road_a_rank() {
    let mut world = first_leg();
    let road = Activity::Travel {
        mode: TravelMode::OnFoot,
        terrain: Terrain::Road,
    };
    let sheet = sheet(&mut world, "pylgrym");
    // Forty hours on foot cost 20 points untrained.
    for (rank, cost) in [(0, 20), (1, 18), (3, 14), (5, 10)] {
        sheet.skills = [(Skill::Wayfaring, rank)].into();
        let percent = sheet.road_strain_percent();
        let whole = spend(100, 0, road, percent, 40 * 60);
        assert_eq!(whole.0, 100 - cost, "rank {rank}");
        // Minute by minute comes to the same.
        let mut parts = (100, 0);
        for _ in 0..40 * 60 {
            parts = spend(parts.0, parts.1, road, percent, 1);
        }
        assert_eq!(parts, whole);
    }
}

#[test]
fn the_best_tending_heals_the_whole_party_faster() {
    // A grave wound takes 30 days. A tenth faster is 28 midnights.
    let days = |rank: u32, in_party: bool| {
        let mut world = first_leg();
        sheet(&mut world, "pylgrym").skills = [(Skill::Tending, rank)].into();
        let donold = person(&world, "donold");
        world.people[donold.index()].in_party = in_party;
        sheet(&mut world, "donold").wounds = vec![Wound::new(Severity::Grave, 100)];
        let mut days = 0;
        while !sheet(&mut world, "donold").wounds.is_empty() {
            let minutes = 24 * 60;
            let day = DebugCommand::AdvanceMinutes { minutes };
            world.apply(Command::Debug(day)).unwrap();
            days += 1;
        }
        days
    };
    assert_eq!(days(0, true), 30);
    assert_eq!(days(1, true), 28);
    assert_eq!(days(5, true), 20);
    assert_eq!(days(5, false), 30, "he was left behind");
}

#[test]
fn rites_add_5_a_rank_and_nothing_without_the_litany() {
    let mut world = first_leg();
    let sheet = sheet(&mut world, "pylgrym");
    for rank in 0..=MAX_RANK {
        sheet.skills = [(Skill::Rites, rank)].into();
        sheet.litany = false;
        assert_eq!(RiteLore::from_sheet(sheet).odds(0, None), None);
        sheet.litany = true;
        let odds = RiteLore::from_sheet(sheet).odds(0, None).unwrap();
        assert_eq!(odds.chance, 40 + 5 * rank);
    }
}

/// Donold is a Nivaer: blade, riding and bow in turn, spent as he sleeps.
#[test]
fn companions_choose_by_background_and_always_the_same_way() {
    let chosen = |background: &str, level: u32, litany: bool| {
        let mut world = first_leg();
        let donold = sheet(&mut world, "donold");
        donold.background = background.into();
        donold.level = level;
        donold.litany = litany;
        let events = sleep(&mut world);
        let taken = events
            .iter()
            .filter(|e| matches!(e, Event::SkillRaised { .. }))
            .count() as u32;
        assert_eq!(taken, level - 1);
        assert!(sheet(&mut world, "pylgrym").skills.is_empty());
        sheet(&mut world, "donold").skills.clone()
    };
    use Skill::*;
    let ranks = |ranks: &[(Skill, u32)]| ranks.iter().copied().collect();
    assert_eq!(chosen("Nivaer", 1, false), ranks(&[]));
    assert_eq!(
        chosen("Nivaer", 3, false),
        ranks(&[(Blade, 1), (Riding, 1)])
    );
    assert_eq!(
        chosen("Nivaer", 10, false),
        ranks(&[(Blade, 3), (Riding, 3), (Bow, 3)])
    );
    assert_eq!(chosen("Nivaer", 10, false), chosen("Nivaer", 10, false));
    // Nobody practises rites without the litany.
    assert_eq!(
        chosen("Kraiark", 3, true),
        ranks(&[(Rites, 1), (Tending, 1)])
    );
    assert_eq!(
        chosen("Kraiark", 3, false),
        ranks(&[(Tending, 1), (Wayfaring, 1)])
    );
    // At the top the path is mastered and the rest goes elsewhere.
    let top = chosen("Nivaer", 30, false);
    assert_eq!(top.values().sum::<u32>(), 29);
    assert_eq!((top[&Blade], top[&Riding], top[&Bow]), (5, 5, 5));
    assert!(!top.contains_key(&Rites));
}

#[test]
fn an_old_sheet_and_an_old_wound_read_as_before() {
    let mut world = first_leg();
    let sheet = sheet(&mut world, "pylgrym");
    sheet.wounds = vec![Wound::new(Severity::Light, 100)];
    let text = ron::to_string(&*sheet).unwrap();
    assert!(!text.contains("skills") && !text.contains("tended"));
    assert_eq!(&ron::from_str::<Character>(&text).unwrap(), sheet);
    let old = "(min:1,max:4,reach:Engaged,kind:Blunt)";
    assert_eq!(ron::from_str::<Weapon>(old).unwrap(), Weapon::FISTS);
}

#[test]
fn the_debug_menu_sets_a_rank() {
    let mut world = first_leg();
    let person = world.player_id().unwrap();
    let mut set = |rank| {
        let skill = Skill::Riding;
        let command = DebugCommand::SetSkill {
            person,
            skill,
            rank,
        };
        world.apply(Command::Debug(command)).map(|_| ())
    };
    assert!(set(6).is_err());
    set(5).unwrap();
    set(0).unwrap();
    assert!(sheet(&mut world, "pylgrym").skills.is_empty());
}
