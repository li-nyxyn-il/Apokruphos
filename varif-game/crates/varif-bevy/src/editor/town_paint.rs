//! The town grid painter's logic: a brush on one cell of one rule layer,
//! resizing a grid, and a blank grid for a place that has none. Works on
//! [`TownGrid`] values; the document records each change as an edit. No
//! egui here, so it can be tested.

use varif_core::{Place, SiteKind, StampMode, TownGrid, MAX_TOWN_HEIGHT};

/// Cells to a pixel of the strategic map: a new grid's origin is its place's
/// map position times this. The core's one world frame owns the number
/// (Casimir, 10 Dec 2026: 744); see [`varif_core::space`].
pub const CELLS_PER_MAP_PIXEL: i32 = varif_core::CELLS_PER_MAP_CELL;

/// The size of a new grid, at least.
pub const NEW_GRID_WIDTH: u32 = 24;
pub const NEW_GRID_DEPTH: u32 = 16;

/// What one stroke of the painter sets on a cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Brush {
    /// The height layer, in steps from 0 to 7.
    Height(u8),
    /// The walkable layer: open (true) or blocked.
    Walkable(bool),
    /// The ramp layer: a ramp (true) or none.
    Ramp(bool),
    /// Moves the site with this key to the cell.
    Site(String),
}

fn set_char(rows: &mut [String], (x, y): (u32, u32), ch: char) -> bool {
    let row = &mut rows[y as usize];
    let at = x as usize;
    if row.as_bytes()[at] == ch as u8 {
        return false;
    }
    row.replace_range(at..at + 1, &ch.to_string());
    true
}

/// `grid` with `brush` on `cell`, or `None` when the cell is off the grid
/// or already so.
pub fn paint(grid: &TownGrid, cell: (u32, u32), brush: &Brush) -> Option<TownGrid> {
    if cell.0 >= grid.width() || cell.1 >= grid.depth() {
        return None;
    }
    let mut after = grid.clone();
    let changed = match brush {
        Brush::Height(height) => {
            let height = (*height).min(MAX_TOWN_HEIGHT);
            set_char(&mut after.height, cell, (b'0' + height) as char)
        }
        Brush::Walkable(open) => set_char(&mut after.walkable, cell, if *open { '.' } else { '#' }),
        Brush::Ramp(ramp) => set_char(&mut after.ramp, cell, if *ramp { 'r' } else { '.' }),
        Brush::Site(key) => after.sites.insert(key.clone(), cell) != Some(cell),
    };
    changed.then_some(after)
}

/// `grid` made `width` columns by `depth` rows: cells are added at the east
/// and south edges (flat, open, no ramp) or taken away there. Refused while
/// a site stands on a cell that would go.
pub fn resize(grid: &TownGrid, width: u32, depth: u32) -> Result<TownGrid, String> {
    if width == 0 || depth == 0 {
        return Err("A grid needs at least one cell.".to_string());
    }
    let off: Vec<&str> = grid
        .sites
        .iter()
        .filter(|(_, &(x, y))| x >= width || y >= depth)
        .map(|(key, _)| key.as_str())
        .collect();
    if !off.is_empty() {
        return Err(format!(
            "Not resized: these sites would be off the grid; move them first: {}.",
            off.join(", ")
        ));
    }
    let fit = |rows: &[String], fill: char| -> Vec<String> {
        (0..depth as usize)
            .map(|y| {
                let mut row: String = rows
                    .get(y)
                    .map(|row| row.chars().take(width as usize).collect())
                    .unwrap_or_default();
                while row.chars().count() < width as usize {
                    row.push(fill);
                }
                row
            })
            .collect()
    };
    let mut after = grid.clone();
    after.height = fit(&grid.height, '0');
    after.walkable = fit(&grid.walkable, '.');
    after.ramp = fit(&grid.ramp, '.');
    Ok(after)
}

/// A flat, open grid for `place`, with its gates down the west edge and its
/// other sites in rows across the middle, every one of them reachable.
/// `origin` is where cell (0, 0) sits in the world, in cells.
pub fn blank_grid(place: &Place, origin: (i32, i32)) -> TownGrid {
    let gates: Vec<&str> = place
        .sites
        .iter()
        .filter(|site| site.kind == SiteKind::Gate)
        .map(|site| site.key.as_str())
        .collect();
    let others: Vec<&str> = place
        .sites
        .iter()
        .filter(|site| site.kind != SiteKind::Gate)
        .map(|site| site.key.as_str())
        .collect();
    let per_row = 6;
    let rows = (others.len() as u32).div_ceil(per_row);
    let depth = NEW_GRID_DEPTH
        .max(4 + 3 * rows + 2)
        .max(2 * gates.len() as u32 + 3);
    let width = NEW_GRID_WIDTH;
    let mut sites = std::collections::BTreeMap::new();
    for (index, key) in gates.iter().enumerate() {
        sites.insert(key.to_string(), (0, 2 + 2 * index as u32));
    }
    for (index, key) in others.iter().enumerate() {
        let index = index as u32;
        sites.insert(
            key.to_string(),
            (4 + 3 * (index % per_row), 4 + 3 * (index / per_row)),
        );
    }
    let rows = |fill: char| vec![fill.to_string().repeat(width as usize); depth as usize];
    TownGrid {
        place: place.key.clone(),
        origin,
        height: rows('0'),
        walkable: rows('.'),
        ramp: rows('.'),
        sites,
        notes: String::new(),
        buildings: Default::default(),
        stamp: StampMode::Ground,
        base: 0,
        cliff: None,
    }
}

/// The first cell, row by row, that is open, reachable from a gate of
/// `place` and stood on by no site: where a new site goes.
pub fn free_cell(grid: &TownGrid, place: &Place) -> Option<(u32, u32)> {
    let gates: Vec<(u32, u32)> = place
        .sites
        .iter()
        .filter(|site| site.kind == SiteKind::Gate)
        .filter_map(|site| grid.site_cell(&site.key))
        .collect();
    let reached = grid.reachable_from(&gates);
    let taken: Vec<(u32, u32)> = grid.sites.values().copied().collect();
    (0..grid.depth())
        .flat_map(|y| (0..grid.width()).map(move |x| (x, y)))
        .find(|&(x, y)| reached[y as usize][x as usize] && !taken.contains(&(x, y)))
}

/// Every open cell no walk from a gate reaches, by rows: the painter marks
/// them, since a site there would be refused.
pub fn unreached(grid: &TownGrid, place: &Place) -> Vec<Vec<bool>> {
    let gates: Vec<(u32, u32)> = place
        .sites
        .iter()
        .filter(|site| site.kind == SiteKind::Gate)
        .filter_map(|site| grid.site_cell(&site.key))
        .collect();
    let reached = grid.reachable_from(&gates);
    (0..grid.depth())
        .map(|y| {
            (0..grid.width())
                .map(|x| grid.walkable(x, y) && !reached[y as usize][x as usize])
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::logic::TEST_MAIN;
    use varif_core::{check_world_file, parse_world_file, Site};

    fn grid() -> TownGrid {
        parse_world_file(TEST_MAIN)
            .unwrap()
            .towns
            .into_iter()
            .find(|town| town.place == "sthepenhall")
            .unwrap()
    }

    /// Each brush sets its own layer and leaves the others; a brush that
    /// changes nothing or misses the grid gives nothing, and a height is
    /// capped.
    #[test]
    fn each_brush_sets_its_own_layer_or_gives_nothing() {
        let grid = grid();
        let painted = paint(&grid, (3, 3), &Brush::Height(4)).unwrap();
        assert_eq!(painted.height_at(3, 3), Some(4));
        assert_eq!(painted.walkable, grid.walkable);
        let painted = paint(&grid, (3, 3), &Brush::Walkable(false)).unwrap();
        assert!(!painted.walkable(3, 3));
        assert_eq!(painted.height, grid.height);
        let painted = paint(&grid, (3, 3), &Brush::Ramp(true)).unwrap();
        assert!(painted.ramp(3, 3));
        let painted = paint(&grid, (3, 3), &Brush::Site("inn".to_string())).unwrap();
        assert_eq!(painted.site_cell("inn"), Some((3, 3)));

        // A brush that changes nothing or misses the grid gives nothing.
        assert_eq!(paint(&grid, (3, 3), &Brush::Height(0)), None);
        assert_eq!(paint(&grid, (3, 3), &Brush::Walkable(true)), None);
        assert_eq!(paint(&grid, (grid.width(), 0), &Brush::Height(3)), None);
        let inn = grid.site_cell("inn").unwrap();
        assert_eq!(paint(&grid, inn, &Brush::Site("inn".to_string())), None);
        assert_eq!(
            paint(&grid, (0, 0), &Brush::Height(9))
                .unwrap()
                .height_at(0, 0),
            Some(i16::from(MAX_TOWN_HEIGHT))
        );
    }

    #[test]
    fn a_grid_grows_flat_and_open_and_shrinks_only_past_its_sites() {
        let grid = grid();
        let (w, d) = (grid.width(), grid.depth());
        let grown = resize(&grid, w + 2, d + 1).unwrap();
        assert_eq!((grown.width(), grown.depth()), (w + 2, d + 1));
        assert_eq!(grown.height_at(w + 1, d), Some(0));
        assert!(grown.walkable(w + 1, d));
        assert!(!grown.ramp(w + 1, d));
        assert_eq!(&grown.height[0][..w as usize], grid.height[0]);
        assert_eq!(resize(&grown, w, d).unwrap(), grid);
        // The dock stands at column 16.
        let error = resize(&grid, 10, d).unwrap_err();
        assert!(error.contains("dock"), "{error}");
        assert!(resize(&grid, 0, d).is_err());
    }

    #[test]
    fn a_blank_grid_passes_the_checks_for_its_place() {
        let mut file = parse_world_file(TEST_MAIN).unwrap();
        for key in ["sthepenhall", "yhlgrym", "atzhaim"] {
            let place = file.places.iter().find(|p| p.key == key).unwrap().clone();
            let blank = blank_grid(&place, (0, 0));
            file.towns.retain(|town| town.place != key);
            file.towns.push(blank);
        }
        check_world_file(&file, None, &[]).unwrap();
    }

    #[test]
    fn a_free_cell_is_open_reached_and_unused() {
        let grid = grid();
        let mut file = parse_world_file(TEST_MAIN).unwrap();
        let place = file
            .places
            .iter_mut()
            .find(|p| p.key == "sthepenhall")
            .unwrap();
        let cell = free_cell(&grid, place).unwrap();
        assert!(grid.walkable(cell.0, cell.1));
        assert!(!grid.sites.values().any(|&at| at == cell));
        assert!(unreached(&grid, place)
            .iter()
            .flatten()
            .all(|cut_off| !cut_off));

        // Wall the gate in: the rest of the town is cut off from it.
        place.sites.push(Site {
            key: "spare".to_string(),
            name: "Spare".to_string(),
            kind: SiteKind::Landmark,
            faces: Vec::new(),
        });
        let gate = grid.site_cell("gate").unwrap();
        let walled = paint(&grid, (gate.0 + 1, gate.1), &Brush::Walkable(false)).unwrap();
        assert!(unreached(&walled, place)
            .iter()
            .flatten()
            .any(|cut_off| *cut_off));
    }
}
