//! Building a town where it stands: putting up, moving and taking down its
//! buildings, laying its streets, walls and stairs, and changing the region
//! of the world it covers. Everything is given in world cells and saved in
//! the town's grid by where it is. Works on [`TownGrid`] values; the document
//! records each change. No egui here, so it can be tested.

use std::collections::BTreeSet;

use varif_core::{Building, Place, Site, SiteKind, TownGrid, WorldCell};

use super::town_paint::{blank_grid, resize};

/// World cells, by `(x, y)`.
pub type Cells = BTreeSet<(i32, i32)>;

/// Paved streets and squares, and the other marks of the walkable layer.
pub const PAVED: char = '.';
pub const COUNTRY: char = ',';
pub const FIELD: char = ';';
pub const WATER: char = '~';
pub const WALL: char = '#';
pub const LOT: char = '+';

/// Cells a region grows past a building put up beside its edge, so that a
/// person can walk round it.
const ROOM: i32 = 2;

/// The width and depth of the region of a town just founded, in cells: 160 m.
const NEW_REGION: i32 = 80;

/// How far from a gate a wall is left open, in cells.
const GATEWAY: i32 = 1;

/// What a stroke lays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lay {
    /// A mark of the walkable layer.
    Mark(char),
    /// Steps, which join cells whatever the height between them.
    Stairs,
}

/// The grid cell of a world cell, whether or not the grid holds it.
fn local(grid: &TownGrid, (x, y): (i32, i32)) -> (i32, i32) {
    (x - grid.origin.0, y - grid.origin.1)
}

/// The grid cell of a world cell on the grid.
fn on_grid(grid: &TownGrid, cell: (i32, i32)) -> Option<(u32, u32)> {
    let (x, y) = local(grid, cell);
    let on = x >= 0 && y >= 0 && x < grid.width() as i32 && y < grid.depth() as i32;
    on.then_some((x as u32, y as u32))
}

fn beside((x, y): (i32, i32)) -> [(i32, i32); 4] {
    [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
}

/// The cells of a building `size` cells wide and deep round `centre`, turned
/// by `turn` degrees.
pub fn rectangle(centre: WorldCell, size: (i32, i32), turn: i32) -> Cells {
    let (sin, cos) = f64::from(turn).to_radians().sin_cos();
    let reach = size.0.max(size.1) + 1;
    let within = |at: f64, side: i32| {
        let half = f64::from(side) / 2.0;
        // A hair over, so that a square turn is not lost to rounding.
        (-half..half).contains(&(at + 1e-6))
    };
    let around = (-reach..=reach).flat_map(|y| (-reach..=reach).map(move |x| (x, y)));
    around
        .filter(|&(x, y)| {
            let (x, y) = (f64::from(x), f64::from(y));
            within(x * cos + y * sin, size.0) && within(y * cos - x * sin, size.1)
        })
        .map(|(x, y)| (centre.x + x, centre.y + y))
        .collect()
}

/// The first and last cell of the rectangle that holds `cells`.
pub fn bounds(cells: &Cells) -> ((i32, i32), (i32, i32)) {
    cells.iter().fold(
        ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN)),
        |(low, high), &(x, y)| ((low.0.min(x), low.1.min(y)), (high.0.max(x), high.1.max(y))),
    )
}

/// `cells` moved by so many cells east and south.
pub fn moved(cells: &Cells, by: (i32, i32)) -> Cells {
    cells.iter().map(|&(x, y)| (x + by.0, y + by.1)).collect()
}

/// `cells` turned a quarter round, about their middle.
pub fn turned(cells: &Cells) -> Cells {
    let (low, high) = bounds(cells);
    // Twice the middle, to stay in whole numbers, and with both sums even or
    // both odd, so that it lands on whole cells.
    let (mx, mut my) = (low.0 + high.0, low.1 + high.1);
    my += (mx + my).rem_euclid(2);
    cells
        .iter()
        .map(|&(x, y)| ((mx + my) / 2 - y, (my - mx) / 2 + x))
        .collect()
}

/// The building that stands on a world cell: its cells, and what it is.
pub fn building_on(grid: &TownGrid, cell: WorldCell) -> Option<(Cells, Building)> {
    let start = (cell.x, cell.y);
    let mark_of = |cell| {
        let (x, y) = on_grid(grid, cell)?;
        grid.building_at(x, y)
    };
    let mark = mark_of(start)?;
    let mut cells = Cells::from([start]);
    let mut queue = vec![start];
    while let Some(at) = queue.pop() {
        for next in beside(at) {
            if mark_of(next) == Some(mark) && cells.insert(next) {
                queue.push(next);
            }
        }
    }
    Some((cells, grid.buildings[&mark].clone()))
}

fn set(rows: &mut [String], (x, y): (u32, u32), mark: char) {
    // Every mark is one byte, as the rules have it.
    let at = x as usize;
    rows[y as usize].replace_range(at..=at, mark.encode_utf8(&mut [0; 4]));
}

/// Puts up a building on `cells`, and grows the region where it needs room.
pub fn put_up(grid: &TownGrid, cells: &Cells, building: &Building) -> Result<TownGrid, String> {
    if building.label.trim().is_empty() {
        return Err("Say what the building is first.".to_string());
    }
    let (low, high) = bounds(cells);
    let (from, to) = (local(grid, low), local(grid, high));
    let mut grid = grown(
        grid,
        [
            ROOM - from.0,
            ROOM - from.1,
            to.0 + ROOM + 1 - grid.width() as i32,
            to.1 + ROOM + 1 - grid.depth() as i32,
        ],
    );
    let spots: Vec<(u32, u32)> = cells.iter().filter_map(|&c| on_grid(&grid, c)).collect();
    if let Some(mark) = spots.iter().find_map(|&(x, y)| grid.building_at(x, y)) {
        return Err(format!(
            "{} stands there already.",
            grid.buildings[&mark].label
        ));
    }
    if let Some((site, _)) = grid.sites.iter().find(|(_, at)| spots.contains(at)) {
        return Err(format!("\"{site}\" is there: move it out of the way."));
    }
    // Buildings side by side with one letter would be one building.
    let near: BTreeSet<char> = cells
        .iter()
        .flat_map(|&cell| beside(cell))
        .filter_map(|cell| on_grid(&grid, cell))
        .filter_map(|(x, y)| grid.building_at(x, y))
        .collect();
    let known = grid.buildings.iter();
    let mark = known
        .filter(|(mark, known)| *known == building && !near.contains(mark))
        .map(|(mark, _)| *mark)
        .next()
        .or_else(|| {
            ('A'..='Z')
                .chain('a'..='z')
                .find(|mark| !grid.buildings.contains_key(mark))
        });
    let Some(mark) = mark else {
        return Err("This town has as many kinds of building as it can hold.".to_string());
    };
    grid.buildings.insert(mark, building.clone());
    for at in spots {
        set(&mut grid.walkable, at, mark);
        set(&mut grid.ramp, at, PAVED);
    }
    Ok(grid)
}

/// Clears `cells`, and leaves the ground there as it is round them.
pub fn cleared(grid: &TownGrid, cells: &Cells) -> TownGrid {
    let mark_at = |(x, y): (u32, u32)| grid.walkable[y as usize].as_bytes()[x as usize] as char;
    let mut around = [(COUNTRY, 0), (FIELD, 0), (PAVED, 0)];
    let edge: Cells = (cells.iter())
        .flat_map(|&cell| beside(cell))
        .filter(|cell| !cells.contains(cell))
        .collect();
    for at in edge.iter().filter_map(|&cell| on_grid(grid, cell)) {
        for (mark, count) in &mut around {
            *count += usize::from(mark_at(at) == *mark);
        }
    }
    let ground = around.iter().max_by_key(|(_, count)| *count);
    let ground = ground.map_or(PAVED, |(mark, _)| *mark);
    let mut after = grid.clone();
    for at in cells.iter().filter_map(|&cell| on_grid(grid, cell)) {
        set(&mut after.walkable, at, ground);
        set(&mut after.ramp, at, PAVED);
    }
    let rows = &after.walkable;
    after
        .buildings
        .retain(|mark, _| rows.iter().any(|row| row.contains(*mark)));
    after
}

/// The cells within `width / 2` of a line, in cells from the world's corner.
pub fn along(line: &[(f64, f64)], width: f64) -> Cells {
    let mut cells = Cells::new();
    let half = (width / 2.0).max(0.5);
    let stretches = line.windows(2).map(|pair| (pair[0], pair[1]));
    let alone = line.first().filter(|_| line.len() == 1);
    for (a, b) in stretches.chain(alone.map(|&at| (at, at))) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let long = dx * dx + dy * dy;
        let span = |a: f64, b: f64| {
            let low = (a.min(b) - half).floor() as i32;
            low..=(a.max(b) + half).ceil() as i32
        };
        for y in span(a.1, b.1) {
            for x in span(a.0, b.0) {
                let (px, py) = (f64::from(x) + 0.5 - a.0, f64::from(y) + 0.5 - a.1);
                let t = if long > 0.0 {
                    ((px * dx + py * dy) / long).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                if (px - dx * t).hypot(py - dy * t) <= half {
                    cells.insert((x, y));
                }
            }
        }
    }
    cells
}

/// Lays `cells` with something. Buildings stay, and a wall leaves a way
/// through at each gate and keeps off the other sites. What is off the region
/// is left out.
pub fn laid(grid: &TownGrid, cells: &Cells, lay: Lay, gates: &[&str]) -> TownGrid {
    let mut after = grid.clone();
    let blocks = matches!(lay, Lay::Mark(WALL | WATER | LOT));
    let kept_open = |(x, y): (u32, u32)| {
        grid.sites.iter().any(|(site, at)| {
            let off = (x.abs_diff(at.0)).max(y.abs_diff(at.1)) as i32;
            off <= if gates.contains(&&**site) { GATEWAY } else { 0 }
        })
    };
    for at in cells.iter().filter_map(|&cell| on_grid(grid, cell)) {
        if grid.building_at(at.0, at.1).is_some() || (blocks && kept_open(at)) {
            continue;
        }
        match lay {
            Lay::Mark(mark) => {
                set(&mut after.walkable, at, mark);
                set(&mut after.ramp, at, PAVED);
            }
            Lay::Stairs => {
                if !grid.walkable(at.0, at.1) {
                    set(&mut after.walkable, at, PAVED);
                }
                set(&mut after.ramp, at, 'r');
            }
        }
    }
    after
}

/// The grid with a site stood on a world cell, which is opened if it is
/// blocked, as a gate through a wall is.
pub fn site_put(
    grid: &TownGrid,
    site: &str,
    gate: bool,
    cell: WorldCell,
) -> Result<TownGrid, String> {
    let Some(at) = on_grid(grid, (cell.x, cell.y)) else {
        return Err("That is outside the town. Drag its edge out first.".to_string());
    };
    if let Some(mark) = grid.building_at(at.0, at.1) {
        let label = &grid.buildings[&mark].label;
        return Err(format!("{label} stands there: put it at the door."));
    }
    let mut after = grid.clone();
    let reach = if gate { GATEWAY } else { 0 };
    for y in -reach..=reach {
        for x in -reach..=reach {
            let Some((x, y)) = on_grid(grid, (cell.x + x, cell.y + y)) else {
                continue;
            };
            if grid.building_at(x, y).is_none() && !grid.walkable(x, y) {
                set(&mut after.walkable, (x, y), PAVED);
            }
        }
    }
    after.sites.insert(site.to_string(), at);
    Ok(after)
}

/// The grid with its west, north, east and south edges moved out by so many
/// cells, or in where that is less than nothing. New ground is open country.
/// A site on an edge goes with it, so that a gate stays in the wall. Refused
/// where a site or a building would be left outside.
pub fn with_edges(grid: &TownGrid, out: [i32; 4]) -> Result<TownGrid, String> {
    let [west, north, east, south] = out;
    let (width, depth) = (grid.width() as i32, grid.depth() as i32);
    let (wide, deep) = (width + west + east, depth + north + south);
    if wide < 4 || deep < 4 {
        return Err("A town needs more room than that.".to_string());
    }
    let mut after = grid.clone();
    after.origin = (grid.origin.0 - west, grid.origin.1 - north);
    let follow = |at: u32, size: i32, low: i32, high: i32| match at as i32 {
        0 => 0,
        at if at == size - 1 => size + low + high - 1,
        at => at + low,
    };
    for (site, at) in &mut after.sites {
        let (x, y) = (
            follow(at.0, width, west, east),
            follow(at.1, depth, north, south),
        );
        if !(0..wide).contains(&x) || !(0..deep).contains(&y) {
            return Err(format!("\"{site}\" would be left outside: move it first."));
        }
        *at = (x as u32, y as u32);
    }
    let fit = |rows: &[String], fill: char| -> Vec<String> {
        let blank = || String::from(fill);
        (-north..depth + south)
            .map(|y| {
                let row = usize::try_from(y).ok().and_then(|y| rows.get(y));
                let Some(row) = row else {
                    return blank().repeat(wide as usize);
                };
                let kept = &row
                    [west.min(0).unsigned_abs() as usize..(width + east.min(0)).max(0) as usize];
                let (before, behind) = (west.max(0) as usize, east.max(0) as usize);
                format!("{}{kept}{}", blank().repeat(before), blank().repeat(behind))
            })
            .collect()
    };
    let count = |rows: &[String]| {
        let marks = rows.iter().flat_map(|row| row.chars());
        marks
            .filter(|mark| grid.buildings.contains_key(mark))
            .count()
    };
    after.walkable = fit(&grid.walkable, COUNTRY);
    if count(&after.walkable) != count(&grid.walkable) {
        return Err("A building would be left outside: move it first.".to_string());
    }
    after.ramp = fit(&grid.ramp, PAVED);
    // The heights are the ground's, and are taken from it again.
    after.height = vec!["0".repeat(wide as usize); deep as usize];
    Ok(after)
}

/// The grid with its edges moved out where they must be, and never in.
fn grown(grid: &TownGrid, out: [i32; 4]) -> TownGrid {
    if out.iter().all(|by| *by <= 0) {
        return grid.clone();
    }
    with_edges(grid, out.map(|by| by.max(0))).unwrap_or_else(|_| grid.clone())
}

/// A region of open country round `centre` for a town just founded: its gates
/// down the west edge, and its other sites spread over the middle.
pub fn founded(place: &Place, centre: WorldCell) -> Result<TownGrid, String> {
    /// Cells from a site to the next, and sites to a row.
    const APART: usize = 14;
    const ROW: usize = 4;
    let gates = |site: &&Site| site.kind == SiteKind::Gate;
    let gate_count = place.sites.iter().filter(gates).count();
    let rows = (place.sites.len() - gate_count).div_ceil(ROW);
    let size = (NEW_REGION as usize).max((gate_count.max(rows) + 1) * APART);
    let half = size as i32 / 2;
    let small = blank_grid(place, (centre.x - half, centre.y - half));
    let mut grid = resize(&small, size as u32, size as u32)?;
    grid.walkable = vec![COUNTRY.to_string().repeat(size); size];
    // The place of one of `count` things, spread about the middle.
    let spread = |at: usize, count: usize| (size / 2 + at * APART - (count - 1) * APART / 2) as u32;
    let (mut gate, mut other) = (0, 0);
    for site in &place.sites {
        let at = if gates(&site) {
            gate += 1;
            (0, spread(gate - 1, gate_count))
        } else {
            other += 1;
            (
                spread((other - 1) % ROW, ROW),
                spread((other - 1) / ROW, rows),
            )
        };
        grid.sites.insert(site.key.clone(), at);
    }
    Ok(grid)
}

/// The sites no walk from a gate reaches, by key.
pub fn cut_off(grid: &TownGrid, place: &Place) -> Vec<String> {
    let gates: Vec<(u32, u32)> = (place.sites.iter())
        .filter(|site| site.kind == SiteKind::Gate)
        .filter_map(|site| grid.site_cell(&site.key))
        .collect();
    let filled;
    let grid = if varif_core::has_lots(grid) {
        filled = varif_core::fill_town(grid, &gates).grid;
        &filled
    } else {
        grid
    };
    let reached = grid.reachable_from(&gates);
    let sites = grid.sites.iter();
    sites
        .filter(|(_, &(x, y))| !reached[y as usize][x as usize])
        .map(|(site, _)| site.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use varif_core::StampMode;

    /// Open country, 20 by 12 cells, with a gate in its west edge.
    fn field() -> TownGrid {
        let rows = |mark: &str| vec![mark.repeat(20); 12];
        TownGrid {
            place: "a".into(),
            origin: (1000, 2000),
            height: rows("0"),
            walkable: rows(","),
            ramp: rows("."),
            sites: [("gate".to_string(), (0, 6))].into(),
            buildings: Default::default(),
            notes: String::new(),
            stamp: StampMode::Ground,
            base: 0,
            cliff: None,
        }
    }

    fn house(storeys: u32) -> Building {
        Building {
            label: "A house".into(),
            storeys: Some(storeys),
        }
    }

    fn at(x: i32, y: i32) -> WorldCell {
        WorldCell::new(1000 + x, 2000 + y)
    }

    #[test]
    fn a_building_has_its_size_whichever_way_it_is_turned() {
        for turn in [0, 90, 180, 270] {
            let cells = rectangle(at(5, 5), (4, 7), turn);
            assert_eq!(cells.len(), 28, "{turn} degrees");
            let ((x0, y0), (x1, y1)) = bounds(&cells);
            let wide = if turn % 180 == 0 { (4, 7) } else { (7, 4) };
            assert_eq!((x1 - x0 + 1, y1 - y0 + 1), wide);
        }
        let aslant = rectangle(at(5, 5), (6, 6), 45).len();
        assert!((32..=41).contains(&aslant), "{aslant}");
        let odd = rectangle(at(5, 5), (4, 7), 0);
        assert_eq!(turned(&odd).len(), 28);
        assert_eq!(turned(&turned(&odd)).len(), 28);
    }

    /// Two houses of one kind side by side stay two, and either can be moved
    /// or taken down without the other.
    #[test]
    fn buildings_side_by_side_stay_apart() {
        let grid = put_up(&field(), &rectangle(at(6, 5), (4, 4), 0), &house(2)).unwrap();
        let grid = put_up(&grid, &rectangle(at(10, 5), (4, 4), 0), &house(2)).unwrap();
        assert_eq!(grid.buildings.len(), 2);
        let (first, what) = building_on(&grid, at(5, 5)).unwrap();
        assert_eq!((first.len(), what), (16, house(2)));

        let over = put_up(&grid, &rectangle(at(8, 5), (4, 4), 0), &house(2));
        assert!(over.unwrap_err().contains("stands there"));

        let grid = cleared(&grid, &first);
        assert!(building_on(&grid, at(5, 5)).is_none());
        assert_eq!(building_on(&grid, at(10, 5)).unwrap().0.len(), 16);
        assert_eq!(grid.buildings.len(), 1);
        // A third, well away from the second, needs no letter of its own.
        let grid = put_up(&grid, &rectangle(at(3, 2), (3, 3), 0), &house(2)).unwrap();
        assert_eq!(grid.buildings.len(), 1);
    }

    /// The region grows round a building put up past its edge, and everything
    /// in it stays where it was in the world.
    #[test]
    fn the_region_grows_round_a_building_and_nothing_in_it_moves() {
        let grid = put_up(&field(), &rectangle(at(6, 5), (4, 4), 0), &house(2)).unwrap();
        let grid = put_up(&grid, &rectangle(at(-5, 5), (4, 4), 0), &house(1)).unwrap();
        assert!(grid.origin.0 < 1000 - 7 && grid.origin.1 == 2000);
        assert_eq!(building_on(&grid, at(5, 5)).unwrap().1, house(2));
        assert_eq!(building_on(&grid, at(-5, 5)).unwrap().1, house(1));
        assert_eq!(grid.walkable.len(), grid.height.len());
        assert!(grid
            .walkable
            .iter()
            .all(|row| row.len() as u32 == grid.width()));
        // The gate keeps to the edge.
        assert_eq!(grid.site_cell("gate"), Some((0, 6)));

        let inward = with_edges(&grid, [-8, 0, 0, 0]);
        assert!(inward.unwrap_err().contains("building"));
        assert_eq!(
            with_edges(&grid, [0, 0, -5, 0]).unwrap().width(),
            grid.width() - 5
        );
    }

    #[test]
    fn a_wall_leaves_a_way_through_at_the_gate_and_stairs_climb() {
        let mut grid = field();
        let line = [(1000.5, 2000.5), (1000.5, 2011.5)];
        let wall = along(&line, 1.0);
        assert_eq!(wall.len(), 12);
        grid = laid(&grid, &wall, Lay::Mark(WALL), &["gate"]);
        let open: Vec<u32> = (0..12).filter(|&y| grid.walkable(0, y)).collect();
        assert_eq!(open, [5, 6, 7]);

        // A gate moved into the wall opens it.
        let grid = site_put(&grid, "gate", true, at(0, 2)).unwrap();
        assert!(grid.walkable(0, 1) && grid.walkable(0, 2) && grid.walkable(0, 3));

        let steps = along(&[(1005.0, 2003.0)], 3.0);
        let grid = laid(&grid, &steps, Lay::Stairs, &[]);
        assert!(grid.ramp(5, 3) && grid.walkable(5, 3));
    }
}
