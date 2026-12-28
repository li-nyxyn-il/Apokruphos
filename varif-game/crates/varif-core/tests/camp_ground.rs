//! Room for a camp (plan track T1): laying one on the ground, being refused,
//! and a rough halt.

mod common;
use common::FIRST_LEG;
use std::collections::BTreeSet;
use varif_core::chunk::{BLOCKED, CLIFF};
use varif_core::{
    lay_camp, load_world, parse_world_file, plan_camp, plan_camp_toward, CampLayout, CampNeeds,
    CampTrouble, Command, CommandError, Distance, Event, GameSave, Item, ItemType, Journey, NoRoom,
    RoomAt, ScatterTable, World, WorldCell, WorldGen, WorldMaps, PITCH_REACH, ROAD, WATER,
};

const TABLE: &str = include_str!("../../../data/world/maps/biome_table.ron");
const SCATTER: &str = include_str!("../../../data/world/maps/scatter.ron");
const HERE: WorldCell = WorldCell { x: 100, y: 100 };

fn people(people: u32) -> CampNeeds {
    CampNeeds {
        people,
        tents: people.div_ceil(2),
        wagons: 0,
        beasts: 0,
        apart: false,
    }
}

fn flat(_: WorldCell) -> Option<(i16, u8)> {
    Some((10, 0))
}

fn world() -> World {
    load_world(FIRST_LEG).expect("the first leg data should load")
}

fn ground(world: &World) -> WorldGen {
    let maps = WorldMaps::from_parts(
        include_bytes!("../../../data/world/maps/height.png"),
        include_str!("../../../data/world/maps/height.ron"),
        include_bytes!("../../../data/world/maps/biome.png"),
        include_str!("../../../data/world/maps/biome.ron"),
        TABLE,
    )
    .unwrap();
    let scatter = ScatterTable::from_text(SCATTER, &maps.table).unwrap();
    WorldGen::new(
        world.game_seed(),
        &parse_world_file(FIRST_LEG).unwrap(),
        maps,
    )
    .with_scatter(scatter)
}

/// Puts the party `minutes` along the road from Sthepenhall to the falls.
fn on_the_road(world: &mut World, minutes: u32) {
    let (from, to) = (
        world.find_place("sthepenhall").unwrap(),
        world.find_place("falls").unwrap(),
    );
    let road = world.road_between(from, to).unwrap();
    let journey = Journey {
        from,
        to,
        length: road.length,
        walked: Distance::from_walk_minutes(minutes),
        encounter_chance: 0,
        last_encounter_roll: None,
    };
    world.town_walk = None;
    world.party_site = None;
    world.party_pos = None;
    world.journey = Some(journey);
}

/// Every rule a camp keeps, whatever ground it is on.
fn check(
    ground: impl Fn(WorldCell) -> Option<(i16, u8)>,
    layout: &CampLayout,
    needs: CampNeeds,
    party: WorldCell,
) {
    assert!(layout.holds(&needs), "{needs:?}: {layout:?}");
    assert_eq!(layout.fires.len(), needs.fires() as usize);
    let solid: Vec<_> = layout.solid().collect();
    let cells: BTreeSet<_> = solid.iter().copied().collect();
    assert_eq!(cells.len(), solid.len(), "nothing overlaps");
    assert!(!cells.contains(&party), "nobody pitches on the player");
    for &cell in solid.iter().chain(&layout.bedrolls) {
        let (_, flags) = ground(cell).unwrap();
        assert_eq!(flags & (ROAD | WATER | BLOCKED | CLIFF), 0, "{cell:?}");
    }
    for tent in layout.tents.iter().chain(&layout.wagons) {
        let (near, far) = (ground(tent.near).unwrap().0, ground(tent.far).unwrap().0);
        assert!(near.abs_diff(far) <= 1);
    }
    for bed in &layout.bedrolls {
        assert!(!cells.contains(bed));
    }
    // The bags are by the first fire, on ground that is nobody's.
    let bags = layout.supplies.expect("there is room for the bags");
    let (_, flags) = ground(bags).unwrap();
    assert_eq!(flags & (ROAD | WATER | BLOCKED | CLIFF), 0, "{bags:?}");
    let seats = layout.fires.iter().flat_map(|fire| &fire.seats);
    assert!(!cells.contains(&bags) && bags != party);
    assert!(!seats.chain(&layout.bedrolls).any(|&cell| cell == bags));
}

#[test]
fn a_camp_grows_with_the_company() {
    for (company, fires, tents) in [(1, 1, 0), (2, 1, 0), (6, 1, 3), (9, 2, 5), (50, 7, 25)] {
        let needs = people(company);
        let layout = lay_camp(&mut flat, HERE, needs, 7).unwrap();
        check(flat, &layout, needs, HERE);
        assert_eq!((layout.fires.len(), layout.tents.len()), (fires, tents));
    }
    let train = CampNeeds {
        people: 20,
        tents: 10,
        wagons: 2,
        beasts: 11,
        apart: false,
    };
    let layout = lay_camp(&mut flat, HERE, train, 7).unwrap();
    check(flat, &layout, train, HERE);
    assert!(lay_camp(&mut flat, HERE, people(200), 7).is_ok());
}

/// Whoever the tents don't cover has a bed by a fire.
#[test]
fn a_camp_short_of_tents_has_beds_in_the_open() {
    for (company, tents, beds) in [(6, 0, 6), (6, 2, 2), (20, 4, 12), (5, 9, 0)] {
        let needs = CampNeeds {
            tents,
            ..people(company)
        };
        let layout = lay_camp(&mut flat, HERE, needs, 7).unwrap();
        check(flat, &layout, needs, HERE);
        assert_eq!(layout.bedrolls.len(), beds, "{company} with {tents}");
    }
}

#[test]
fn the_same_ground_and_seed_give_the_same_camp() {
    let lay = |seed| lay_camp(&mut flat, HERE, people(12), seed).unwrap();
    assert_eq!(lay(7), lay(7));
    assert_ne!(lay(7), lay(8));
}

/// A pass: a road three cells wide between cliffs, with a verge of
/// `verge` cells on one side of it.
fn pass(verge: i32) -> impl Fn(WorldCell) -> Option<(i16, u8)> {
    move |cell| {
        let across = cell.x - HERE.x;
        Some(match across {
            -1..=1 => (10, ROAD),
            _ if (2..2 + verge).contains(&across) => (10, 0),
            _ => (40, CLIFF),
        })
    }
}

#[test]
fn a_narrow_pass_holds_two_and_refuses_nine() {
    let narrow = pass(1);
    let two = lay_camp(&mut &narrow, HERE, people(2), 7).unwrap();
    check(&narrow, &two, people(2), HERE);
    let refused = lay_camp(&mut &narrow, HERE, people(9), 7).unwrap_err();
    assert_eq!(
        refused,
        NoRoom {
            fits: 2,
            of: 9,
            but_for_wagons: false,
            nearest: None
        }
    );
    assert_eq!(refused.to_string(), "There is room here for 2 of your 9.");
    let nothing = lay_camp(&mut pass(0), HERE, people(1), 7).unwrap_err();
    assert_eq!(nothing.fits, 0);
    assert_eq!(nothing.to_string(), "There is no room for a camp here.");
}

#[test]
fn a_wagon_can_be_what_does_not_fit() {
    let needs = CampNeeds {
        people: 2,
        tents: 0,
        wagons: 1,
        beasts: 2,
        apart: false,
    };
    // Room for two by a fire, and nothing else.
    let glade = |cell: WorldCell| {
        let (x, y) = ((cell.x - HERE.x).abs(), (cell.y - HERE.y).abs());
        Some((10, if x <= 2 && y <= 2 { 0 } else { BLOCKED }))
    };
    let refused = lay_camp(&mut &glade, HERE, needs, 7).unwrap_err();
    assert!(refused.but_for_wagons);
    assert_eq!(refused.fits, 2);
}

#[test]
fn room_in_sight_is_pointed_out() {
    // The pass ends in a meadow to the north.
    let edge = HERE.y - PITCH_REACH - 4;
    let narrow = pass(1);
    let ground = |cell: WorldCell| {
        if cell.y < edge {
            Some((10, 0))
        } else {
            narrow(cell)
        }
    };
    let refused = lay_camp(&mut &ground, HERE, people(9), 7).unwrap_err();
    let Some(RoomAt::InSight { metres, way }) = refused.nearest else {
        panic!("{refused:?}");
    };
    assert_eq!(way, "north");
    assert!((40..=70).contains(&metres), "{metres}");
}

#[test]
fn a_camp_never_spans_water_or_a_cliff() {
    // A dry strip between a river and a step too high to climb, and good
    // ground past both.
    let ground = |cell: WorldCell| {
        Some(match cell.x - HERE.x {
            4..=5 => (10, WATER),
            ..=-5 => (14, 0),
            _ => (10, 0),
        })
    };
    for company in [2, 5, 8, 12] {
        let layout = lay_camp(&mut &ground, HERE, people(company), 7).unwrap();
        check(ground, &layout, people(company), HERE);
        for cell in layout.solid() {
            assert!((-4..4).contains(&(cell.x - HERE.x)), "{cell:?}");
        }
    }
}

#[test]
fn the_party_pitches_on_the_real_ground_and_the_camp_is_saved() {
    let mut world = world();
    let gen = ground(&world);
    for minutes in [40, 90, 150] {
        on_the_road(&mut world, minutes);
        let before = world.clone();
        let layout = plan_camp(&world, &gen, None).unwrap();
        assert_eq!(world, before, "planning changes nothing");
        assert_eq!(plan_camp(&world, &gen, None).unwrap(), layout);
        world
            .apply(Command::PitchCamp {
                layout: layout.clone(),
            })
            .unwrap();
        assert!(world.camped);
        let text = world.to_ron().unwrap();
        let loaded = GameSave::from_ron(&text).unwrap().world;
        assert_eq!(loaded.camp, Some(layout));
        world.apply(Command::PackUp).unwrap();
        assert_eq!(world.camp, None);
    }
}

/// The outline can be shifted before the camp is pitched, and stays within
/// reach of the party.
#[test]
fn a_camp_can_be_laid_a_little_to_one_side() {
    let mut world = world();
    let gen = ground(&world);
    on_the_road(&mut world, 90);
    let here = plan_camp(&world, &gen, None).unwrap().fires[0].at;
    let first = |dx, dy| {
        let toward = Some(here.offset(dx, dy));
        let camp = plan_camp_toward(&world, &gen, None, toward).unwrap();
        assert!(camp.holds(&world.camp_needs()));
        camp.fires[0].at
    };
    assert_eq!(first(0, 0), here);
    let shifts = [(8, 0), (-8, 0), (0, 8), (0, -8)];
    let moved: BTreeSet<_> = shifts.map(|(dx, dy)| first(dx, dy)).into();
    assert!(moved.len() > 2, "{moved:?}");
    let far = first(500, 0);
    assert!((far.x - here.x).abs() <= 2 * PITCH_REACH);
}

/// Ground cut by hand into a pass, over the shipped maps: the road runs
/// between walls 30 steps high, from 60 minutes in.
#[test]
fn in_a_pass_cut_by_hand_the_party_is_sent_back() {
    let mut world = world();
    let mut gen = ground(&world);
    let (cut_from, here) = (60, 75);
    on_the_road(&mut world, here);
    let journey = world.journey.unwrap();
    let track = gen.track("sthepenhall", "falls").unwrap();
    let along = |minutes: u32| {
        let share = track.length() * i64::from(minutes) / i64::from(journey.length.walk_minutes());
        if track.from == "sthepenhall" {
            share
        } else {
            track.length() - share
        }
    };
    let (a, b) = (along(cut_from), along(here + 15));
    let road: BTreeSet<WorldCell> = (a.min(b)..=a.max(b)).map(|s| track.cell_at(s)).collect();
    let near: BTreeSet<WorldCell> = road
        .iter()
        .flat_map(|c| (-2..=2).flat_map(move |y| (-2..=2).map(move |x| c.offset(x, y))))
        .collect();
    let mut walls: std::collections::BTreeMap<_, varif_core::ChunkEdits> = Default::default();
    for cell in road
        .iter()
        .flat_map(|c| (-40..=40).flat_map(move |y| (-40..=40).map(move |x| c.offset(x, y))))
        .collect::<BTreeSet<_>>()
    {
        if near.contains(&cell) {
            continue;
        }
        // Teeth, so that no two cells of the heights beside it are level.
        let (x, y) = cell.in_chunk();
        let rise = if (cell.x + cell.y) % 2 == 0 { 30 } else { 40 };
        walls
            .entry(cell.chunk())
            .or_default()
            .cells
            .push(varif_core::HeightEdit {
                x: x as u8,
                y: y as u8,
                dh: rise,
            });
    }
    for (coord, mut edits) in walls {
        edits.cells.sort_by_key(|edit| (edit.y, edit.x));
        gen.maps.edits.set_chunk(coord, edits);
    }

    // Everyone in the world comes along.
    for person in &mut world.people {
        person.in_party = true;
    }
    let company = world.camp_needs().people;
    assert!(company >= 8);

    let Err(CampTrouble::NoRoom(refused)) = plan_camp(&world, &gen, None) else {
        panic!("they do not fit in the pass");
    };
    assert_eq!(refused.of, company);
    assert!(refused.fits < company);
    assert!(
        matches!(refused.nearest, Some(RoomAt::Back { minutes }) if (10..=30).contains(&minutes)),
        "{refused:?}"
    );

    // What they can always do.
    world.apply(Command::RoughHalt).unwrap();
    assert!(world.camped && world.rough_halt);
}

fn stock(world: &mut World, items: &[(ItemType, u32)]) {
    for person in &mut world.people {
        if let Some(sheet) = person.sheet.as_mut() {
            sheet.inventory.clear();
        }
    }
    let player = world.player_id().unwrap();
    let sheet = world.people[player.index()].sheet.as_mut().unwrap();
    for &(kind, count) in items {
        sheet.carry(Item::supply(kind, count));
    }
}

fn tire(world: &mut World, fatigue: u32) {
    for person in world.people.iter_mut().filter(|p| p.in_party) {
        if let Some(sheet) = person.sheet.as_mut() {
            sheet.fatigue = fatigue;
            sheet.road_rest_debt = false;
        }
    }
}

fn player_fatigue(world: &World) -> u32 {
    let player = world.player_id().unwrap();
    world.people[player.index()].sheet.as_ref().unwrap().fatigue
}

#[test]
fn a_rough_halt_gives_half_the_rest_and_burns_nothing() {
    let mut camp = world();
    on_the_road(&mut camp, 60);
    let supplies = [
        (ItemType::Food, 3),
        (ItemType::Water, 3),
        (ItemType::Wood, 3),
    ];
    stock(&mut camp, &supplies);
    tire(&mut camp, 60);
    let mut rough = camp.clone();
    camp.apply(Command::MakeCamp).unwrap();
    camp.apply(Command::Rest).unwrap();

    let clock = (rough.date, rough.hour, rough.minute);
    let events = rough.apply(Command::RoughHalt).unwrap();
    assert!(matches!(events.first(), Some(Event::HaltedRough { .. })));
    assert_eq!((rough.date, rough.hour, rough.minute), clock);
    let player = rough.player_id().unwrap();
    assert_eq!(
        rough.apply(Command::SetWatch {
            watcher: Some(player)
        }),
        Err(CommandError::WatchNeedsFire)
    );
    assert!(rough.lessons().is_empty(), "there is no evening");
    let events = rough.apply(Command::Rest).unwrap();
    assert!(matches!(
        events.first(),
        Some(Event::Rested { rough: true, .. })
    ));
    let line = varif_core::text::event_line(&rough, &events[0]);
    assert!(
        line.starts_with("The party sleeps badly for eight hours. Uses 2 food, 2 water. No fire:"),
        "{line}"
    );
    assert_eq!(player_fatigue(&camp), 65);
    assert_eq!(player_fatigue(&rough), 62);
    assert_eq!(rough.party_ids().len(), camp.party_ids().len());
    rough.apply(Command::PackUp).unwrap();
    assert!(!rough.camped && !rough.rough_halt);
}

#[test]
fn an_exhausted_and_starving_party_is_never_stuck() {
    for halt in [Command::RoughHalt, Command::MakeCamp] {
        let mut world = world();
        on_the_road(&mut world, 60);
        stock(&mut world, &[]);
        tire(&mut world, 0);
        world.apply(halt).unwrap();
        world.apply(Command::Rest).unwrap();
        world.apply(Command::PackUp).unwrap();
        let to = world.journey.unwrap().to;
        world
            .apply(Command::Travel {
                to,
                time: varif_core::GameMinutes::from_hours(1),
            })
            .unwrap();
    }
}

#[test]
fn a_camp_too_small_or_in_town_is_refused() {
    let mut world = world();
    let layout = lay_camp(&mut flat, HERE, people(2), 7).unwrap();
    let pitch = Command::PitchCamp { layout };
    assert_eq!(
        world.apply(pitch),
        Err(CommandError::CannotCampInTown),
        "in Sthepenhall"
    );
    assert_eq!(
        world.apply(Command::RoughHalt),
        Err(CommandError::CannotCampInTown)
    );
    on_the_road(&mut world, 60);
    let layout = CampLayout::default();
    assert_eq!(
        world.apply(Command::PitchCamp { layout }),
        Err(CommandError::CampTooSmall)
    );
    assert!(!world.camped);
}

/// A save made in a camp from before camps had a layout.
#[test]
fn an_old_save_made_in_camp_loads() {
    let mut world = world();
    on_the_road(&mut world, 60);
    world.apply(Command::MakeCamp).unwrap();
    let text = world.to_ron().unwrap();
    assert!(!text.contains("rough_halt") && !text.contains("camp:"));
    let mut loaded = GameSave::from_ron(&text).unwrap().world;
    assert_eq!(loaded, world);
    loaded.apply(Command::Rest).unwrap();
    loaded.apply(Command::PackUp).unwrap();
}
