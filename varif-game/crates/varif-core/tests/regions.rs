//! Regions are data: the world file lists them, places name them by key, and
//! a new region needs no change to the code.

mod common;
use common::FIRST_LEG;
use varif_core::{
    check_world_file, legacy_regions, load_world, parse_world_file, world_file_text, DataError,
    Region, RegionId, WorldFile,
};

fn file() -> WorldFile {
    parse_world_file(FIRST_LEG).unwrap()
}

fn region(key: &str, name: &str) -> Region {
    Region {
        key: RegionId::new(key),
        name: name.to_string(),
        notes: String::new(),
        latitude_mdeg: None,
        sun_colour: None,
        climate: None,
    }
}

#[test]
fn the_four_pynumbra_load_from_the_regions_file() {
    let world = load_world(FIRST_LEG).unwrap();
    let keys: Vec<&str> = world.regions.iter().map(|r| r.key.key()).collect();
    assert_eq!(keys, ["aphlora", "maphlia", "shentzlia", "ptormia"]);
    let yhlgrym = world.find_place("yhlgrym").unwrap();
    assert_eq!(world.region_name_of(yhlgrym), Some("Shentzlia"));
    // Sthepenhall, where the game starts, is counted in Maphlia.
    assert_eq!(world.region_name_of(world.party_at), Some("Maphlia"));
}

#[test]
fn a_fifth_region_needs_no_code() {
    let mut file = file();
    file.regions.push(region("kamlor", "Kamlor"));
    let lytzvia = file.places.iter_mut().find(|p| p.key == "lytzvia").unwrap();
    lytzvia.region = Some(RegionId::new("kamlor"));
    assert_eq!(check_world_file(&file, None, &[]), Ok(()));
    let world = load_world(&world_file_text(&file)).unwrap();
    let lytzvia = world.find_place("lytzvia").unwrap();
    assert_eq!(world.region_name_of(lytzvia), Some("Kamlor"));
}

/// The checker refuses a place in an unknown region, two regions with one
/// key, a key that is not lower case and a region with a blank name.
#[test]
fn the_checker_refuses_bad_regions() {
    let unknown = |file: &mut WorldFile| {
        let place = file.places.iter_mut().find(|p| p.key == "yhlgrym").unwrap();
        place.region = Some(RegionId::new("atlantis"));
    };
    // Each case: its name, the change to the file and the error.
    type Case<'a> = (&'a str, &'a dyn Fn(&mut WorldFile), DataError);
    let cases: [Case; 4] = [
        (
            "unknown region",
            &unknown,
            DataError::UnknownRegion {
                place: "yhlgrym".to_string(),
                region: "atlantis".to_string(),
            },
        ),
        (
            "duplicate key",
            &|file| file.regions.push(region("shentzlia", "Shentzlia again")),
            DataError::DuplicateRegion("shentzlia".to_string()),
        ),
        (
            "upper-case key",
            &|file| file.regions.push(region("Kamlor", "Kamlor")),
            DataError::BadRegionKey("Kamlor".to_string()),
        ),
        (
            "blank name",
            &|file| file.regions.push(region("kamlor", "  ")),
            DataError::BlankRegionName("kamlor".to_string()),
        ),
    ];
    for (name, change, expected) in cases {
        let mut file = file();
        change(&mut file);
        assert_eq!(check_world_file(&file, None, &[]), Err(expected), "{name}");
    }
}

/// A world file from before the regions file gets the four regions, and
/// its places may still name a region the old way.
#[test]
fn an_old_world_file_gets_the_four_regions_and_keeps_its_region_names() {
    let text = r#"(
        start: (year: 192, month: 1, day: 1, seed: 1, party_at: "yhlgrym"),
        places: [(key: "yhlgrym", name: "Yhlgrym", kind: TempleCity, region: Some(Shentzlia))],
    )"#;
    let world = load_world(text).unwrap();
    assert_eq!(world.regions, legacy_regions());
    let yhlgrym = world.find_place("yhlgrym").unwrap();
    assert_eq!(
        world.place(yhlgrym).unwrap().region,
        Some(RegionId::SHENTZLIA)
    );
}

#[test]
fn a_new_place_takes_the_region_of_where_the_party_stands() {
    let mut world = load_world(FIRST_LEG).unwrap();
    // From Yhlgrym, in Shentzlia, so the new place is not in the start's region.
    let here = world.find_place("yhlgrym").unwrap();
    world.party_at = here;
    world.party_site = None;
    world
        .apply(varif_core::Command::AddPlace {
            name: "Old Mill".to_string(),
            length: varif_core::Distance::from_leagues(2),
        })
        .unwrap();
    let mill = world.find_place("old-mill").unwrap();
    assert_eq!(world.region_name_of(mill), world.region_name_of(here));
    assert!(world.region_name_of(mill).is_some());
}

/// A region's sun colour (Pixel Vista step 59) is optional data: written
/// only when set, read back as set, and the default when not.
#[test]
fn a_regions_sun_colour_round_trips_and_defaults() {
    let mut file = file();
    let text = world_file_text(&file);
    assert!(!text.contains("sun_colour"), "unset, it is not written");
    let maphlia = file
        .regions
        .iter_mut()
        .find(|r| r.key == RegionId::MAPHLIA)
        .unwrap();
    maphlia.sun_colour = Some("Sunset Gold".to_string());
    let world = load_world(&world_file_text(&file)).unwrap();
    // The party starts at Sthepenhall, in Maphlia: its sun is Maphlia's.
    let region = world.party_region().unwrap();
    assert_eq!(region.key, RegionId::MAPHLIA);
    assert_eq!(region.sun_colour(), "Sunset Gold");
    let aphlora = world.region(&RegionId::APHLORA).unwrap();
    assert_eq!(aphlora.sun_colour(), varif_core::DEFAULT_SUN_COLOUR);
}
