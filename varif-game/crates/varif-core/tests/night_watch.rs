//! Warding a camp (Rites and Wards design, step P6): someone sits up by the
//! fire, or the camp lies at a leaguestone.

use varif_core::combat::{FightCause, Haunt, HauntSource, HauntState, Side, MOUNTAIN_ELEVATION};
use varif_core::combat::{MOUNTAIN_NIGHTS_TO_RETURN, WARD_ROUNDS};
use varif_core::{
    load_world, AdvanceKind, Command, CommandError, Distance, Event, ItemType, Journey, MobId,
    PersonId, World,
};

mod common;
use common::FIRST_LEG;

/// The party in camp, with the player and one companion at least.
fn camp() -> (World, PersonId, PersonId) {
    let mut world = load_world(FIRST_LEG).unwrap();
    world.camped = true;
    let player = world.player_id().unwrap();
    let other = world.party_ids()[1];
    (world, player, other)
}

fn watch(world: &mut World, watcher: Option<PersonId>) -> Result<Vec<Event>, CommandError> {
    world.apply(Command::SetWatch { watcher })
}

fn without_wood(world: &mut World) {
    for person in &mut world.people {
        if let Some(sheet) = person.sheet.as_mut() {
            sheet.inventory.retain(|i| i.item_type != ItemType::Wood);
        }
    }
}

/// The party's fatigue, first the player's.
fn fatigue(world: &World) -> Vec<u32> {
    let sheet = |id: PersonId| world.people[id.index()].sheet.as_ref().unwrap();
    let party = world.party_ids().into_iter();
    party.map(|id| sheet(id).fatigue).collect()
}

fn tire(world: &mut World) {
    for id in world.party_ids() {
        world.people[id.index()].sheet.as_mut().unwrap().fatigue = 50;
    }
}

/// On the road from Yhlgrym to Atzhaim, or back, `minutes` along it.
fn on_the_road(world: &mut World, back: bool, minutes: u32) {
    let at = |key| world.find_place(key).unwrap();
    let (mut from, mut to) = (at("yhlgrym"), at("atzhaim"));
    if back {
        std::mem::swap(&mut from, &mut to);
    }
    let length = world.road_between(from, to).unwrap().length;
    world.camped = false;
    world.party_at = from;
    world.party_site = None;
    world.party_pos = None;
    world.journey = Some(Journey {
        from,
        to,
        length,
        walked: Distance::from_walk_minutes(minutes),
        encounter_chance: 0,
        last_encounter_roll: None,
    });
}

#[test]
fn the_watcher_gets_no_rest_and_the_others_do() {
    let (mut world, _, other) = camp();
    tire(&mut world);
    assert!(!world.camp_is_warded());
    let events = watch(&mut world, Some(other)).unwrap();
    assert_eq!(
        events,
        [Event::WatchSet {
            watcher: Some(other)
        }]
    );
    assert!(world.camp_is_warded());
    let all_rest = {
        let mut world = world.clone();
        watch(&mut world, None).unwrap();
        world.apply(Command::Rest).unwrap();
        fatigue(&world)
    };
    world.apply(Command::Rest).unwrap();
    let after = fatigue(&world);
    assert_eq!(after[0], all_rest[0]);
    assert!(after[0] > 50);
    assert!(after[1] <= 50 && all_rest[1] > 50, "{after:?}");
    assert_eq!(world.watching(), Some(other), "for the next night too");

    world.apply(Command::PackUp).unwrap();
    assert_eq!(world.watching(), None);
    assert!(!world.camp_is_warded());
    on_the_road(&mut world, false, 60);
    world.apply(Command::MakeCamp).unwrap();
    assert_eq!(world.watching(), None);
}

#[test]
fn a_watch_needs_a_camp_a_fire_and_someone_of_the_party() {
    let (mut world, player, _) = camp();
    let stranger = world.person_by_key("jhonnohj").unwrap();
    let refused = |world: &World, who| {
        let mut after = world.clone();
        let error = watch(&mut after, Some(who)).unwrap_err();
        assert_eq!(&after, world);
        error
    };
    assert_eq!(
        refused(&world, stranger),
        CommandError::NotInParty(stranger)
    );
    let mut cold = world.clone();
    without_wood(&mut cold);
    assert_eq!(refused(&cold, player), CommandError::WatchNeedsFire);
    world.camped = false;
    assert_eq!(refused(&world, player), CommandError::NotCamped);
}

/// Without wood on the night there is no fire, so the watcher sleeps and
/// nothing is kept out. The last wood lasts the night it is burned.
#[test]
fn the_watch_lasts_as_long_as_the_fire() {
    let (mut world, player, _) = camp();
    let sheet = world.people[player.index()].sheet.as_ref().unwrap();
    let wood = |i: &&varif_core::Item| i.item_type == ItemType::Wood;
    let mut last = sheet.inventory.iter().find(wood).unwrap().clone();
    last.count = 1;
    without_wood(&mut world);
    let sheet = world.people[player.index()].sheet.as_mut().unwrap();
    sheet.inventory.push(last);
    watch(&mut world, Some(player)).unwrap();
    world.apply(Command::Rest).unwrap();
    assert!(!world.can_burn_a_fire());
    assert!(world.camp_is_warded(), "the embers still glow");
    world.advance(61, AdvanceKind::Spend);
    assert!(!world.camp_is_warded());
    tire(&mut world);
    world.apply(Command::Rest).unwrap();
    assert!(fatigue(&world)[0] > 50, "with no fire they slept");
}

/// The haunting spirit still comes after its nights in the mountains, but
/// finds the party of a watched camp warded.
#[test]
fn a_haunting_spirit_still_comes_to_a_watched_camp_but_finds_it_warded() {
    for watched in [false, true] {
        let (mut world, player, _) = camp();
        let at = world.party_at;
        world.places[at.0 as usize].elevation = Some(MOUNTAIN_ELEVATION);
        world.haunts.push(Haunt {
            spirit: 7,
            mob: MobId::new("mahni"),
            source: HauntSource::WraithDefeat,
            state: HauntState::Dormant,
            mountain_nights: MOUNTAIN_NIGHTS_TO_RETURN - 1,
            started_on: world.date,
            rite_night: None,
        });
        if watched {
            watch(&mut world, Some(player)).unwrap();
        }
        world.hour = 20;
        let events = world.apply(Command::Rest).unwrap();
        assert!(events.iter().any(|e| matches!(
            e,
            Event::FightBegan {
                cause: FightCause::Haunt { .. },
                ..
            }
        )));
        assert_eq!(events.contains(&Event::CampWarded), watched);
        let fight = &world.fight.as_ref().unwrap().fight;
        for f in fight.fighters.values() {
            let ward = if watched && f.side == Side::PARTY {
                WARD_ROUNDS
            } else {
                0
            };
            assert_eq!(f.ward, ward);
        }
    }
}

/// How far the road's stone stands from Yhlgrym, in minutes' walk: 2.18
/// leagues, halfway to the fork of the high road.
const STONE: u32 = 131;

/// The road's one stone stands [`STONE`] from Yhlgrym, whichever
/// way the party goes. A camp there needs no watch.
#[test]
fn a_camp_at_a_leaguestone_is_warded_with_nobody_awake() {
    let mut world = load_world(FIRST_LEG).unwrap();
    without_wood(&mut world);
    let length = {
        on_the_road(&mut world, false, 0);
        world.journey.unwrap().length.walk_minutes()
    };
    for (back, minutes, near) in [
        (false, STONE, true),
        (false, STONE - 30, true),
        (false, STONE + 31, false),
        (false, 60, false),
        (true, length - STONE, true),
        (true, STONE, false),
    ] {
        on_the_road(&mut world, back, minutes);
        assert_eq!(world.at_leaguestone(), near, "{back} {minutes}");
        let events = world.apply(Command::MakeCamp).unwrap();
        assert_eq!(events.contains(&Event::CampedAtLeaguestone), near);
        assert_eq!(world.camp_is_warded(), near);
    }
}

#[test]
fn walking_to_or_past_a_leaguestone_says_so_once() {
    let mut world = load_world(FIRST_LEG).unwrap();
    on_the_road(&mut world, false, STONE - 60);
    let to = world.journey.unwrap().to;
    let mut met = Vec::new();
    for _ in 0..3 {
        let time = varif_core::GameMinutes::from_hours(2);
        let hours = Command::Travel { to, time };
        for event in world.apply(hours).unwrap() {
            if let Event::LeaguestoneReached { back } = event {
                met.push(back);
            }
        }
    }
    assert_eq!(met.len(), 1, "{met:?}");
}

/// A save from before leaguestones and watches loads, with neither.
#[test]
fn a_save_without_the_new_fields_loads() {
    let (world, _, _) = camp();
    assert_eq!(world.leaguestones.len(), 1);
    let text = world.to_ron().unwrap();
    assert!(!text.contains("watcher") && !text.contains("fire_until"));
    let mut old = world.clone();
    old.leaguestones.clear();
    let text = old.to_ron().unwrap();
    assert!(!text.contains("leaguestones"));
    assert_eq!(World::from_ron(&text).unwrap(), old);
}
