//! Town grids: the rule layers of a place's walkable map (height, walkable,
//! ramp, and where each site stands), loaded with the world and checked.

mod common;
use common::FIRST_LEG;
use varif_core::{
    check_world_file, load_world, parse_world_file, DataError, StampMode, TownGrid, WorldFile,
};

fn file() -> WorldFile {
    parse_world_file(FIRST_LEG).unwrap()
}

fn town<'a>(file: &'a mut WorldFile, place: &str) -> &'a mut TownGrid {
    file.towns.iter_mut().find(|t| t.place == place).unwrap()
}

/// Puts `ch` at column `x` of row `y` of a layer.
fn set(rows: &mut [String], x: u32, y: u32, ch: char) {
    let row = &mut rows[y as usize];
    row.replace_range(x as usize..x as usize + 1, &ch.to_string());
}

fn refused(file: &WorldFile) -> DataError {
    check_world_file(file, None, &[]).unwrap_err()
}

#[test]
fn the_placeholder_towns_load_onto_their_places() {
    let world = load_world(FIRST_LEG).unwrap();
    for key in ["sthepenhall", "yhlgrym"] {
        let place = world.place(world.find_place(key).unwrap()).unwrap();
        let grid = place
            .grid
            .as_ref()
            .unwrap_or_else(|| panic!("{key} has no grid"));
        for site in &place.sites {
            let (x, y) = grid.site_cell(&site.key).unwrap();
            assert!(grid.walkable(x, y), "{key} {}", site.key);
        }
    }
}

/// Neighbours join when the step is one or a ramp bridges it, and a
/// blocked cell joins nothing.
#[test]
fn neighbours_join_when_the_step_is_one_or_a_ramp_bridges_it() {
    let grid = TownGrid {
        place: "test".to_string(),
        origin: (0, 0),
        height: vec!["0133".to_string()],
        walkable: vec!["....".to_string()],
        ramp: vec!["...r".to_string()],
        sites: Default::default(),
        notes: String::new(),
        buildings: Default::default(),
        stamp: Default::default(),
        base: 0,
        cliff: None,
    };
    assert!(grid.connects((0, 0), (1, 0)), "a step of one is a slope");
    assert!(!grid.connects((1, 0), (2, 0)), "a step of two is a cliff");
    let mut ramped = grid.clone();
    ramped.ramp = vec!["..r.".to_string()];
    assert!(ramped.connects((1, 0), (2, 0)), "a ramp crosses the cliff");
    assert!(!grid.connects((0, 0), (2, 0)), "only next-door cells join");
    let mut blocked = grid.clone();
    blocked.walkable = vec![".#..".to_string()];
    assert!(
        !blocked.connects((0, 0), (1, 0)),
        "a blocked cell joins nothing"
    );
}

/// The checker refuses a site on a blocked cell or walled in, a site with
/// no cell, a cell for a site the place lacks, a site off the grid, a town
/// for an unknown place or a place with no sites, two towns for one place,
/// and layers that are not the same rectangle.
#[test]
fn the_checker_refuses_broken_towns() {
    let site = |site: &str| (String::from("yhlgrym"), site.to_string());
    let around = |grid: &mut TownGrid, x: u32, y: u32| {
        for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
            set(
                &mut grid.walkable,
                (x as i32 + dx) as u32,
                (y as i32 + dy) as u32,
                '#',
            );
        }
    };
    // Each case: its name, the change to the file and the error.
    type Case = (&'static str, Box<dyn Fn(&mut WorldFile)>, DataError);
    let cases: Vec<Case> = vec![
        (
            "site on a blocked cell",
            Box::new(|file| {
                let grid = town(file, "yhlgrym");
                let (x, y) = grid.sites["inn"];
                set(&mut grid.walkable, x, y, '#');
            }),
            {
                let (place, site) = site("inn");
                DataError::SiteNotWalkable { place, site }
            },
        ),
        (
            "site no gate can reach",
            Box::new(move |file| {
                let grid = town(file, "yhlgrym");
                let (x, y) = grid.sites["inn"];
                around(grid, x, y);
            }),
            {
                let (place, site) = site("inn");
                DataError::SiteUnreachable { place, site }
            },
        ),
        (
            "site with no cell",
            Box::new(|file| {
                town(file, "yhlgrym").sites.remove("inn");
            }),
            {
                let (place, site) = site("inn");
                DataError::UnplacedSite { place, site }
            },
        ),
        (
            "cell for a site the place lacks",
            Box::new(|file| {
                town(file, "yhlgrym")
                    .sites
                    .insert("harbour".to_string(), (1, 1));
            }),
            {
                let (place, site) = site("harbour");
                DataError::UnknownTownSite { place, site }
            },
        ),
        (
            "site off the grid",
            Box::new(|file| {
                town(file, "yhlgrym")
                    .sites
                    .insert("inn".to_string(), (999, 0));
            }),
            {
                let (place, site) = site("inn");
                DataError::SiteOffGrid { place, site }
            },
        ),
        (
            "town for an unknown place",
            Box::new(|file| {
                let mut stray = file.towns[0].clone();
                stray.place = "nowhere".to_string();
                file.towns.push(stray);
            }),
            DataError::TownForUnknownPlace("nowhere".to_string()),
        ),
        (
            "town for a place with no sites",
            Box::new(|file| {
                let mut heedhaim = file.towns[0].clone();
                heedhaim.place = "heedhaim".to_string();
                file.towns.push(heedhaim);
            }),
            DataError::TownWithoutSites("heedhaim".to_string()),
        ),
        (
            "two towns for one place",
            Box::new(|file| {
                let twin = file.towns[0].clone();
                file.towns.push(twin);
            }),
            DataError::DuplicateTown(file().towns[0].place.clone()),
        ),
    ];
    for (name, change, expected) in cases {
        let mut file = file();
        change(&mut file);
        assert_eq!(refused(&file), expected, "{name}");
    }

    // The layers must be the same rectangle.
    type Change = fn(&mut TownGrid);
    let shapes: [(&str, Change); 2] = [
        ("a row short", |grid| {
            grid.ramp.pop();
        }),
        ("a row long", |grid| grid.walkable[0].push('.')),
    ];
    for (name, change) in shapes {
        let mut file = file();
        change(town(&mut file, "yhlgrym"));
        assert!(
            matches!(refused(&file), DataError::BadTownShape { place, .. } if place == "yhlgrym"),
            "{name}"
        );
    }
}

#[test]
fn a_cliff_around_a_site_cuts_it_off_and_a_ramp_opens_it() {
    let mut file = file();
    let grid = town(&mut file, "yhlgrym");
    let (x, y) = grid.sites["inn"];
    // Raise the inn three steps above its neighbours.
    set(&mut grid.height, x, y, '3');
    for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
        set(
            &mut grid.height,
            (x as i32 + dx) as u32,
            (y as i32 + dy) as u32,
            '0',
        );
    }
    assert_eq!(
        refused(&file),
        DataError::SiteUnreachable {
            place: "yhlgrym".to_string(),
            site: "inn".to_string(),
        }
    );
    let grid = town(&mut file, "yhlgrym");
    set(&mut grid.ramp, x, y, 'r');
    assert_eq!(check_world_file(&file, None, &[]), Ok(()));
}

#[test]
fn a_height_layer_refuses_what_is_no_height() {
    let mut file = file();
    let grid = town(&mut file, "yhlgrym");
    set(&mut grid.height, 0, 0, '9');
    assert!(
        check_world_file(&file, None, &[]).is_ok(),
        "no 0 to 7 cap (C2 step 31)"
    );
    let grid = town(&mut file, "yhlgrym");
    set(&mut grid.height, 0, 0, '#');
    assert_eq!(
        refused(&file),
        DataError::BadTownCell {
            place: "yhlgrym".to_string(),
            layer: "height".to_string(),
            x: 0,
            y: 0,
            found: '#',
        }
    );
}

#[test]
fn a_height_row_with_spaces_holds_whole_numbers() {
    let mut file = file();
    let grid = town(&mut file, "yhlgrym");
    let width = grid.width() as usize;
    let mut heights = vec![0i16; width];
    heights[0] = -30;
    heights[1] = 400;
    grid.height[0] = varif_core::write_height_row(&heights);
    assert!(grid.height[0].starts_with("-30 400 0"));
    assert_eq!(grid.height_at(0, 0), Some(-30));
    assert_eq!(grid.height_at(1, 0), Some(400));
    assert_eq!(grid.width() as usize, width);
    assert!(check_world_file(&file, None, &[]).is_ok());

    let grid = town(&mut file, "yhlgrym");
    grid.height[0] = format!("{} x", "0 ".repeat(width - 1).trim_end());
    assert_eq!(
        refused(&file),
        DataError::BadTownCell {
            place: "yhlgrym".to_string(),
            layer: "height".to_string(),
            x: width as u32 - 1,
            y: 0,
            found: 'x',
        }
    );
    let grid = town(&mut file, "yhlgrym");
    grid.height[0] = "0 ".repeat(width + 1).trim_end().to_string();
    assert!(matches!(refused(&file), DataError::BadTownShape { .. }));
}

#[test]
fn a_height_row_is_written_a_character_a_cell_where_it_can_be() {
    assert_eq!(varif_core::write_height_row(&[0, 1, 9]), "019");
    let ends = [0, 9, 10, 35, 36, 51, -10, -1];
    assert_eq!(varif_core::write_height_row(&ends), "09AZapqz");
    assert_eq!(varif_core::row_heights("09AZapqz"), Some(ends.to_vec()));
    assert_eq!(varif_core::write_height_row(&[0, 52]), "0 52");
    assert_eq!(varif_core::row_heights("0 -2 300"), Some(vec![0, -2, 300]));
    assert_eq!(varif_core::row_heights("0 b"), None);
}

/// A grid is terraced unless it says draped, and keeps its notes; neither
/// the default stamp nor empty notes are written.
#[test]
fn a_grid_is_terraced_unless_it_says_draped() {
    let mut file = file();
    assert_eq!(town(&mut file, "yhlgrym").stamp, StampMode::Terraced);
    let text = varif_core::world_file_text(&file);
    assert!(!text.contains("stamp:"), "the default is not written");
    town(&mut file, "yhlgrym").stamp = StampMode::Draped;
    let text = varif_core::world_file_text(&file);
    assert!(text.contains("stamp: Draped"));
    let back = parse_world_file(&text).unwrap();
    assert_eq!(
        back.towns
            .iter()
            .find(|t| t.place == "yhlgrym")
            .unwrap()
            .stamp,
        StampMode::Draped
    );

    town(&mut file, "yhlgrym").notes = "PLACEHOLDER until the real town.".to_string();
    let again = parse_world_file(&varif_core::world_file_text(&file)).unwrap();
    assert_eq!(again, file);
    town(&mut file, "yhlgrym").notes.clear();
    assert!(!varif_core::world_file_text(&file).contains("notes: \"\""));
}
