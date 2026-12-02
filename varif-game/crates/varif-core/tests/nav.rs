//! The pathfinding library (roadmap step 11): an integer cost grid per
//! travel mode, barriers on cell edges, crossings that open them, A*, and
//! HPA* over blocks, checked against A* on random grids.

use varif_core::{
    astar, mode_grid, Barrier, CrossingEdge, Entrances, Hierarchy, MapCell, NavGrid, NavPath, Rng,
    TravelMode, BLOCKED,
};

fn at(x: i32, y: i32) -> MapCell {
    MapCell::new(x, y)
}

/// Checks that `path` is a real walk on `grid` from `from` to `to` and
/// that its minutes are the sum of its steps.
fn assert_walk(grid: &NavGrid, path: &NavPath, from: MapCell, to: MapCell) {
    assert_eq!(path.cells.first(), Some(&from));
    assert_eq!(path.cells.last(), Some(&to));
    let mut minutes = 0u64;
    for pair in path.cells.windows(2) {
        let step = grid
            .step_cost(pair[0], pair[1])
            .unwrap_or_else(|| panic!("no step from {:?} to {:?}", pair[0], pair[1]));
        minutes += u64::from(step);
    }
    assert_eq!(minutes, path.minutes);
}

// --- The grid --------------------------------------------------------------

#[test]
fn a_step_costs_the_cell_entered_so_costs_differ_by_direction() {
    let mut grid = NavGrid::new(2, 1, 1);
    grid.set_cost(at(1, 0), 5);

    assert_eq!(grid.step_cost(at(0, 0), at(1, 0)), Some(5));
    assert_eq!(grid.step_cost(at(1, 0), at(0, 0)), Some(1));
}

#[test]
fn only_side_by_side_cells_on_the_grid_are_a_step() {
    let grid = NavGrid::new(3, 3, 1);

    assert_eq!(grid.step_cost(at(0, 0), at(1, 1)), None, "diagonal");
    assert_eq!(grid.step_cost(at(0, 0), at(2, 0)), None, "two apart");
    assert_eq!(grid.step_cost(at(0, 0), at(-1, 0)), None, "off the grid");
    assert_eq!(grid.step_cost(at(0, 0), at(0, 0)), None, "the same cell");
    assert_eq!(grid.cost(at(3, 0)), None);
}

#[test]
fn a_blocked_cell_and_a_closed_edge_cannot_be_crossed() {
    let mut grid = NavGrid::new(3, 1, 1);
    grid.set_cost(at(2, 0), BLOCKED);
    grid.set_edge(at(0, 0), at(1, 0), BLOCKED);

    assert_eq!(grid.step_cost(at(1, 0), at(2, 0)), None);
    assert_eq!(grid.step_cost(at(0, 0), at(1, 0)), None);
    assert_eq!(
        grid.step_cost(at(1, 0), at(0, 0)),
        None,
        "edges close both ways"
    );
}

#[test]
fn a_crossing_adds_its_minutes_to_the_step() {
    let mut grid = NavGrid::new(2, 1, 2);
    grid.set_edge(at(1, 0), at(0, 0), 5);

    assert_eq!(grid.edge(at(0, 0), at(1, 0)), Some(5));
    assert_eq!(grid.step_cost(at(0, 0), at(1, 0)), Some(7));
}

// --- A* --------------------------------------------------------------------

#[test]
fn a_path_to_where_you_stand_is_that_cell_and_costs_nothing() {
    let grid = NavGrid::new(3, 3, 4);
    let path = astar(&grid, at(1, 1), at(1, 1)).unwrap();
    assert_eq!(path.cells, vec![at(1, 1)]);
    assert_eq!(path.minutes, 0);
}

#[test]
fn a_straight_run_costs_each_cell_entered() {
    let grid = NavGrid::new(5, 1, 2);
    let path = astar(&grid, at(0, 0), at(4, 0)).unwrap();
    assert_eq!(path.cells.len(), 5);
    assert_eq!(path.minutes, 8);
    assert_walk(&grid, &path, at(0, 0), at(4, 0));
}

#[test]
fn a_path_goes_around_a_wall_of_blocked_cells() {
    let mut grid = NavGrid::new(5, 5, 1);
    for y in 0..=3 {
        grid.set_cost(at(2, y), BLOCKED);
    }
    let path = astar(&grid, at(0, 0), at(4, 0)).unwrap();
    assert_eq!(path.minutes, 12);
    assert!(path.cells.contains(&at(2, 4)));
    assert_walk(&grid, &path, at(0, 0), at(4, 0));
}

#[test]
fn a_path_takes_the_cheaper_way_round_dear_ground() {
    let mut grid = NavGrid::new(3, 3, 1);
    grid.set_cost(at(1, 1), 10);
    let path = astar(&grid, at(0, 1), at(2, 1)).unwrap();
    assert_eq!(path.minutes, 4);
    assert!(!path.cells.contains(&at(1, 1)));
}

/// A river down the edges between columns 1 and 2, with a ford at row 2
/// costing three extra minutes.
fn river_with_ford() -> NavGrid {
    let mut grid = NavGrid::new(5, 3, 1);
    for y in 0..3 {
        grid.set_edge(at(1, y), at(2, y), BLOCKED);
    }
    grid.set_edge(at(1, 2), at(2, 2), 3);
    grid
}

#[test]
fn a_river_is_crossed_only_at_its_ford() {
    let grid = river_with_ford();
    let path = astar(&grid, at(0, 0), at(4, 0)).unwrap();
    assert_eq!(path.minutes, 11);
    let crossing = path
        .cells
        .windows(2)
        .position(|pair| pair[0].x == 1 && pair[1].x == 2)
        .unwrap();
    assert_eq!(path.cells[crossing].y, 2);
    assert_walk(&grid, &path, at(0, 0), at(4, 0));
}

#[test]
fn nothing_is_found_without_a_way_through() {
    let mut grid = river_with_ford();
    grid.set_edge(at(1, 2), at(2, 2), BLOCKED);
    assert_eq!(astar(&grid, at(0, 0), at(4, 0)), None);
}

#[test]
fn nothing_is_found_from_or_to_a_blocked_or_missing_cell() {
    let mut grid = NavGrid::new(3, 3, 1);
    grid.set_cost(at(2, 2), BLOCKED);
    assert_eq!(astar(&grid, at(0, 0), at(2, 2)), None);
    assert_eq!(astar(&grid, at(2, 2), at(0, 0)), None);
    assert_eq!(astar(&grid, at(0, 0), at(5, 0)), None);
    assert_eq!(astar(&grid, at(-1, 0), at(0, 0)), None);
}

// --- Per mode --------------------------------------------------------------

#[test]
fn a_ford_is_open_on_foot_and_on_horseback_but_not_to_a_caravan() {
    let base = NavGrid::new(5, 3, 1);
    let barriers: Vec<Barrier> = (0..3)
        .map(|y| Barrier {
            a: at(1, y),
            b: at(2, y),
            blocks: TravelMode::ALL.to_vec(),
        })
        .collect();
    let crossings = vec![CrossingEdge {
        a: at(1, 2),
        b: at(2, 2),
        modes: vec![TravelMode::OnFoot, TravelMode::Horse],
        extra: 3,
    }];

    for mode in [TravelMode::OnFoot, TravelMode::Horse] {
        let grid = mode_grid(&base, mode, &barriers, &crossings);
        assert_eq!(
            astar(&grid, at(0, 0), at(4, 0)).map(|p| p.minutes),
            Some(11),
            "{mode:?}"
        );
    }
    let caravan = mode_grid(&base, TravelMode::Caravan, &barriers, &crossings);
    assert_eq!(astar(&caravan, at(0, 0), at(4, 0)), None);
}

#[test]
fn a_barrier_closes_only_the_modes_it_blocks() {
    let base = NavGrid::new(2, 1, 1);
    let pass = vec![Barrier {
        a: at(0, 0),
        b: at(1, 0),
        blocks: vec![TravelMode::Caravan],
    }];

    let on_foot = mode_grid(&base, TravelMode::OnFoot, &pass, &[]);
    let caravan = mode_grid(&base, TravelMode::Caravan, &pass, &[]);
    assert_eq!(on_foot.step_cost(at(0, 0), at(1, 0)), Some(1));
    assert_eq!(caravan.step_cost(at(0, 0), at(1, 0)), None);
}

// --- HPA* ------------------------------------------------------------------

/// Costs 1 to 9, a fifth of the cells blocked, a tenth of the edges closed
/// and a few edges crossings of 1 to 20 extra minutes.
fn random_grid(rng: &mut Rng, width: u32, height: u32) -> NavGrid {
    let mut grid = NavGrid::new(width, height, 1);
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let cost = if rng.chance(20) {
                BLOCKED
            } else {
                1 + (rng.next_u64() % 9) as u32
            };
            grid.set_cost(at(x, y), cost);
            for next in [at(x + 1, y), at(x, y + 1)] {
                if next.x >= width as i32 || next.y >= height as i32 {
                    continue;
                }
                if rng.chance(10) {
                    grid.set_edge(at(x, y), next, BLOCKED);
                } else if rng.chance(3) {
                    grid.set_edge(at(x, y), next, 1 + (rng.next_u64() % 20) as u32);
                }
            }
        }
    }
    grid
}

fn random_cell(rng: &mut Rng, grid: &NavGrid) -> MapCell {
    at(
        (rng.next_u64() % u64::from(grid.width())) as i32,
        (rng.next_u64() % u64::from(grid.height())) as i32,
    )
}

/// Grids whose sides are and are not whole blocks.
const SHAPES: [(u32, u32, u32); 4] = [(32, 32, 8), (37, 29, 8), (50, 21, 16), (9, 40, 32)];

#[test]
fn hpa_with_every_border_cell_an_entrance_costs_what_a_star_costs() {
    let mut found = 0;
    for seed in 0..12u64 {
        let mut rng = Rng::new(seed);
        let (width, height, block) = SHAPES[seed as usize % SHAPES.len()];
        let grid = random_grid(&mut rng, width, height);
        let hierarchy = Hierarchy::new(grid.clone(), block, Entrances::EveryCell);
        for _ in 0..25 {
            let (from, to) = (random_cell(&mut rng, &grid), random_cell(&mut rng, &grid));
            let plain = astar(&grid, from, to);
            let blocked = hierarchy.path(from, to);
            assert_eq!(
                plain.as_ref().map(|p| p.minutes),
                blocked.as_ref().map(|p| p.minutes),
                "seed {seed}, {from:?} to {to:?}"
            );
            if let Some(path) = blocked {
                assert_walk(&grid, &path, from, to);
                found += 1;
            }
        }
    }
    assert!(found > 100, "only {found} of the random trips had a way");
}

#[test]
fn sparse_hpa_reaches_the_same_places_and_is_never_cheaper_than_a_star() {
    for seed in 100..112u64 {
        let mut rng = Rng::new(seed);
        let (width, height, block) = SHAPES[seed as usize % SHAPES.len()];
        let grid = random_grid(&mut rng, width, height);
        let hierarchy = Hierarchy::new(grid.clone(), block, Entrances::Sparse);
        for _ in 0..25 {
            let (from, to) = (random_cell(&mut rng, &grid), random_cell(&mut rng, &grid));
            let plain = astar(&grid, from, to);
            let sparse = hierarchy.path(from, to);
            assert_eq!(
                plain.is_some(),
                sparse.is_some(),
                "seed {seed}, {from:?} to {to:?}"
            );
            if let (Some(plain), Some(sparse)) = (plain, sparse) {
                assert!(sparse.minutes >= plain.minutes);
                assert_walk(&grid, &sparse, from, to);
            }
        }
    }
}

#[test]
fn sparse_entrances_are_fewer_than_every_border_cell() {
    let grid = NavGrid::new(64, 64, 1);
    let every = Hierarchy::new(grid.clone(), 16, Entrances::EveryCell);
    let sparse = Hierarchy::new(grid, 16, Entrances::Sparse);
    // Every cell beside a block border: all but the 58 x 58 cells away
    // from the six inner border columns and rows.
    assert_eq!(every.entrances(), 64 * 64 - 58 * 58);
    // An open side is one run of 16, so it gets a transition at each end;
    // where two sides meet at a block corner, they share the corner cells.
    assert_eq!(sparse.entrances(), 60);
}

#[test]
fn hpa_inside_a_single_block_matches_a_star() {
    let grid = river_with_ford();
    let hierarchy = Hierarchy::new(grid.clone(), 32, Entrances::EveryCell);
    assert_eq!(hierarchy.entrances(), 0);
    let path = hierarchy.path(at(0, 0), at(4, 0)).unwrap();
    assert_eq!(path.minutes, 11);
    assert_walk(&grid, &path, at(0, 0), at(4, 0));
    assert_eq!(hierarchy.path(at(0, 0), at(9, 9)), None);
}

#[test]
fn hpa_finds_a_way_that_leaves_the_block_and_comes_back() {
    // Inside the left block, a wall splits top from bottom; the only way
    // round is through the right block.
    let mut grid = NavGrid::new(8, 4, 1);
    for x in 0..4 {
        grid.set_cost(at(x, 1), BLOCKED);
    }
    let hierarchy = Hierarchy::new(grid.clone(), 4, Entrances::EveryCell);
    let path = hierarchy.path(at(0, 0), at(0, 3)).unwrap();
    assert_eq!(
        Some(path.minutes),
        astar(&grid, at(0, 0), at(0, 3)).map(|p| p.minutes)
    );
    assert!(path.cells.iter().any(|cell| cell.x >= 4));
    assert_walk(&grid, &path, at(0, 0), at(0, 3));
}

#[test]
fn routes_are_identical_across_runs() {
    let mut rng = Rng::new(42);
    let grid = random_grid(&mut rng, 37, 29);
    let trips: Vec<(MapCell, MapCell)> = (0..30)
        .map(|_| (random_cell(&mut rng, &grid), random_cell(&mut rng, &grid)))
        .collect();
    let mut again = Rng::new(42);
    let same = random_grid(&mut again, 37, 29);
    assert_eq!(grid, same);

    for entrances in [Entrances::EveryCell, Entrances::Sparse] {
        let first = Hierarchy::new(grid.clone(), 8, entrances);
        let second = Hierarchy::new(same.clone(), 8, entrances);
        assert_eq!(first, second);
        for &(from, to) in &trips {
            assert_eq!(first.path(from, to), second.path(from, to));
            assert_eq!(first.path(from, to), first.path(from, to));
        }
    }
    for &(from, to) in &trips {
        assert_eq!(astar(&grid, from, to), astar(&same, from, to));
    }
}
