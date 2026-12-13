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
        stamp: Default::default(),
    };
    assert!(grid.connects((0, 0), (1, 0)), "a step of one is a slope");
    assert!(!grid.connects((1, 0), (2, 0)), "a step of two is a cliff");
    let mut ramped = grid.clone();
    ramped.ramp = vec!["..r.".to_string()];
    assert!(ramped.connects((1, 0), (2, 0)), "a ramp crosses the cliff");
    assert!(!grid.connects((0, 0), (2, 0)), "only next-door cells join");
}

#[test]
fn a_blocked_cell_joins_nothing() {
    let grid = TownGrid {
        place: "test".to_string(),
        origin: (0, 0),
        height: vec!["00".to_string()],
        walkable: vec![".#".to_string()],
        ramp: vec!["..".to_string()],
        sites: Default::default(),
        notes: String::new(),
        stamp: Default::default(),
    };
    assert!(!grid.connects((0, 0), (1, 0)));
}

#[test]
fn a_site_on_a_blocked_cell_is_refused() {
    let mut file = file();
    let grid = town(&mut file, "yhlgrym");
    let (x, y) = grid.sites["inn"];
    set(&mut grid.walkable, x, y, '#');
    assert_eq!(
        refused(&file),
        DataError::SiteNotWalkable {
            place: "yhlgrym".to_string(),
            site: "inn".to_string(),
        }
    );
}

#[test]
fn a_site_no_gate_can_reach_is_refused() {
    let mut file = file();
    let grid = town(&mut file, "yhlgrym");
    let (x, y) = grid.sites["inn"];
    for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
        set(
            &mut grid.walkable,
            (x as i32 + dx) as u32,
            (y as i32 + dy) as u32,
            '#',
        );
    }
    assert_eq!(
        refused(&file),
        DataError::SiteUnreachable {
            place: "yhlgrym".to_string(),
            site: "inn".to_string(),
        }
    );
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
fn every_site_needs_a_cell() {
    let mut file = file();
    town(&mut file, "yhlgrym").sites.remove("inn");
    assert_eq!(
        refused(&file),
        DataError::UnplacedSite {
            place: "yhlgrym".to_string(),
            site: "inn".to_string(),
        }
    );
}

#[test]
fn a_cell_for_a_site_the_place_lacks_is_refused() {
    let mut file = file();
    town(&mut file, "yhlgrym")
        .sites
        .insert("harbour".to_string(), (1, 1));
    assert_eq!(
        refused(&file),
        DataError::UnknownTownSite {
            place: "yhlgrym".to_string(),
            site: "harbour".to_string(),
        }
    );
}

#[test]
fn a_site_off_the_grid_is_refused() {
    let mut file = file();
    town(&mut file, "yhlgrym")
        .sites
        .insert("inn".to_string(), (999, 0));
    assert_eq!(
        refused(&file),
        DataError::SiteOffGrid {
            place: "yhlgrym".to_string(),
            site: "inn".to_string(),
        }
    );
}

#[test]
fn a_height_layer_takes_any_digit_and_refuses_a_letter() {
    let mut file = file();
    let grid = town(&mut file, "yhlgrym");
    set(&mut grid.height, 0, 0, '9');
    assert!(
        check_world_file(&file, None, &[]).is_ok(),
        "no 0 to 7 cap (C2 step 31)"
    );
    let grid = town(&mut file, "yhlgrym");
    set(&mut grid.height, 0, 0, 'a');
    assert_eq!(
        refused(&file),
        DataError::BadTownCell {
            place: "yhlgrym".to_string(),
            layer: "height".to_string(),
            x: 0,
            y: 0,
            found: 'a',
        }
    );
}

#[test]
fn a_height_row_with_spaces_holds_whole_numbers() {
    let mut file = file();
    let grid = town(&mut file, "yhlgrym");
    let width = grid.width() as usize;
    let mut heights = vec![0i16; width];
    heights[0] = -3;
    heights[1] = 40;
    grid.height[0] = varif_core::write_height_row(&heights);
    assert!(grid.height[0].starts_with("-3 40 0"));
    assert_eq!(grid.height_at(0, 0), Some(-3));
    assert_eq!(grid.height_at(1, 0), Some(40));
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
fn a_digit_row_is_written_back_as_digits() {
    assert_eq!(varif_core::write_height_row(&[0, 1, 9]), "019");
    assert_eq!(varif_core::write_height_row(&[0, 10]), "0 10");
    assert_eq!(varif_core::row_heights("019"), Some(vec![0, 1, 9]));
    assert_eq!(varif_core::row_heights("0 -2 300"), Some(vec![0, -2, 300]));
    assert_eq!(varif_core::row_heights("0 b"), None);
}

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
}

#[test]
fn the_layers_must_be_the_same_rectangle() {
    let mut file = file();
    town(&mut file, "yhlgrym").ramp.pop();
    assert!(matches!(refused(&file), DataError::BadTownShape { place, .. } if place == "yhlgrym"));
    let mut file = self::file();
    town(&mut file, "yhlgrym").walkable[0].push('.');
    assert!(matches!(refused(&file), DataError::BadTownShape { place, .. } if place == "yhlgrym"));
}

#[test]
fn a_town_needs_a_place_with_sites() {
    let mut file = file();
    let mut stray = file.towns[0].clone();
    stray.place = "nowhere".to_string();
    file.towns.push(stray);
    assert_eq!(
        refused(&file),
        DataError::TownForUnknownPlace("nowhere".to_string())
    );

    let mut file = self::file();
    let mut falls = file.towns[0].clone();
    falls.place = "falls".to_string();
    file.towns.push(falls);
    assert_eq!(
        refused(&file),
        DataError::TownWithoutSites("falls".to_string())
    );
}

#[test]
fn one_town_per_place() {
    let mut file = file();
    let twin = file.towns[0].clone();
    let place = twin.place.clone();
    file.towns.push(twin);
    assert_eq!(refused(&file), DataError::DuplicateTown(place));
}

#[test]
fn a_town_grid_keeps_its_notes_and_writes_none_when_it_has_none() {
    let mut file = file();
    town(&mut file, "yhlgrym").notes = "PLACEHOLDER until the real town.".to_string();
    let again = parse_world_file(&varif_core::world_file_text(&file)).unwrap();
    assert_eq!(again, file);
    town(&mut file, "yhlgrym").notes.clear();
    assert!(!varif_core::world_file_text(&file).contains("notes: \"\""));
}
