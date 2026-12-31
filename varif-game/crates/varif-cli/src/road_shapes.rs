//! `varif road-shapes [trace|draft] [--dry-run] [--set-leagues] [--data <folder>] [<from> <to>]...`:
//! gives roads their shape on the strategic map (C2 step 28) and writes it
//! into `roads.ron`.
//!
//! - `trace` (the default) follows the road as drawn on the strategic map
//!   image, `umbara_roads_only.png` (Casimir, 12 Dec 2026: for the slice
//!   roads, map the points onto the road drawn on the strategic map).
//! - `draft` runs the planner on terrain cost alone (no road bonus, 5b) over
//!   the height and biome maps in `world/maps`, for a road the map does not
//!   draw. Today those maps cover only the slice route.
//!
//! With no roads named it does the slice's three: the falls to Sthepenhall,
//! the falls to Yhlgrym and Yhlgrym to Atzhaim. A road may be named either
//! way round; its shape always runs from its `from` to its `to`. Each end is
//! the place's position in `map_layout.ron`. The road's `leagues` is left as
//! it is (the shape is only where the road runs), unless `--set-leagues` is
//! given: then each road that gets a shape also gets its drawn length, to the
//! nearest league (Casimir, 16 Dec 2026: drawn lengths everywhere).
//!
//! A trace that spends more than [`MOST_OFF_STROKE`] percent of its way off
//! the drawn roads is not written: the map most likely does not draw that
//! road, and `draft` is the way to give it a shape. Run it again after the
//! map or the layout changes; `--dry-run` prints what it would write.

use std::path::Path;
use varif_core::road_shape::shape_points;
use varif_core::{
    draft_on_terrain, parse_map_layout, parse_world_file, read_world_dir, save_world_dir,
    shape_distance, trace_drawn_road, Distance, FoundShape, MapCell, StrategicImage, WorldMaps,
    SHAPE_LENGTH_SHARE, SLICE_ROADS,
};

/// The most of a trace, in percent of its cells, that may be off the drawn
/// roads before it is refused. ASSUMPTION: 10%. The slice roads' traces are
/// all under 5%.
pub const MOST_OFF_STROKE: usize = 10;

/// The strategic map image, in the data folder.
pub const STRATEGIC_IMAGE: &str = "umbara_roads_only.png";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Trace,
    Draft,
}

/// A shape's length to the nearest whole league, for `--set-leagues`.
fn drawn_leagues(shape: &[(i32, i32)]) -> Distance {
    let minutes = shape_distance(shape).walk_minutes();
    let per = Distance::LEAGUE.walk_minutes();
    Distance::from_walk_minutes((minutes + per / 2) / per * per)
}

/// What became of one road.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub from: String,
    pub to: String,
    /// The shape written, or why there is none.
    pub shape: Result<Vec<(i32, i32)>, String>,
    /// How much of the trace is off the drawn roads, in cells.
    pub off_stroke: usize,
    pub path_cells: usize,
}

/// Finds the shapes for `roads` (by place key, either way round) in the data
/// folder `dir`, and writes them into its `world/roads.ron` unless `dry_run`.
/// An error is a problem with the data folder itself.
fn shapes(
    dir: &Path,
    way: Way,
    roads: &[(String, String)],
    dry_run: bool,
    set_leagues: bool,
) -> Result<Vec<Outcome>, String> {
    let world_dir = dir.join("world");
    let text = read_world_dir(&world_dir).map_err(|e| format!("world: {e}"))?;
    let before = parse_world_file(&text).map_err(|e| format!("world: {e}"))?;
    let layout_path = dir.join("map_layout.ron");
    let layout = std::fs::read_to_string(&layout_path)
        .map_err(|e| format!("{}: {e}", layout_path.display()))?;
    let placed = parse_map_layout(&layout).map_err(|e| e.to_string())?;
    let finder: Box<dyn Fn(MapCell, MapCell) -> Option<FoundShape>> = match way {
        Way::Trace => {
            let path = dir.join(STRATEGIC_IMAGE);
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let image =
                StrategicImage::from_png(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
            Box::new(move |a, b| trace_drawn_road(&image, a, b))
        }
        Way::Draft => {
            let maps =
                WorldMaps::read(&world_dir.join("maps")).map_err(|e| format!("world/maps: {e}"))?;
            Box::new(move |a, b| draft_on_terrain(&maps, a, b))
        }
    };
    let at = |key: &str| {
        placed
            .get(key)
            .map(|&(x, y)| MapCell::new(x as i32, y as i32))
            .ok_or_else(|| format!("the map layout gives \"{key}\" no position"))
    };
    let mut after = before.clone();
    let mut outcomes = Vec::new();
    for (a, b) in roads {
        let found = after
            .roads
            .iter_mut()
            .find(|r| (&r.from, &r.to) == (a, b) || (&r.from, &r.to) == (b, a));
        let Some(road) = found else {
            outcomes.push(Outcome {
                from: a.clone(),
                to: b.clone(),
                shape: Err("there is no road between them".to_string()),
                off_stroke: 0,
                path_cells: 0,
            });
            continue;
        };
        let mut outcome = Outcome {
            from: road.from.clone(),
            to: road.to.clone(),
            shape: Err(String::new()),
            off_stroke: 0,
            path_cells: 0,
        };
        outcome.shape = match (at(&road.from), at(&road.to)) {
            _ if !road.line.is_empty() => {
                Err("it was drawn by hand in the editor's World view; change it there".to_string())
            }
            (Err(e), _) | (_, Err(e)) => Err(e),
            (Ok(start), Ok(end)) => match finder(start, end) {
                None => Err(match way {
                    Way::Trace => "an end is off the map image".to_string(),
                    Way::Draft => "the height and biome maps give no way between them".to_string(),
                }),
                Some(found) => {
                    outcome.off_stroke = found.off_stroke;
                    outcome.path_cells = found.path_cells;
                    if found.off_stroke * 100 > found.path_cells * MOST_OFF_STROKE {
                        Err(format!(
                            "{} of the trace's {} map cells are off the drawn roads; the map most likely does not draw this road (try `draft`)",
                            found.off_stroke, found.path_cells
                        ))
                    } else {
                        road.shape = shape_points(&found.points);
                        if set_leagues {
                            road.leagues = drawn_leagues(&road.shape);
                        }
                        Ok(road.shape.clone())
                    }
                }
            },
        };
        outcomes.push(outcome);
    }
    if !dry_run {
        save_world_dir(&world_dir, &before, &after).map_err(|e| e.to_string())?;
    }
    Ok(outcomes)
}

/// One line for a road: its shape's points and length against its leagues,
/// or why it has none.
fn line(outcome: &Outcome, leagues: Option<f64>) -> String {
    match &outcome.shape {
        Ok(shape) => {
            let length = shape_distance(shape).leagues();
            let mut text = format!(
                "{} to {}: {} points, {length:.1} leagues along the shape",
                outcome.from,
                outcome.to,
                shape.len()
            );
            if let Some(leagues) = leagues {
                let share = (length - leagues) / leagues * 100.0;
                text.push_str(&format!(" against {leagues} in roads.ron ({share:+.0}%)"));
                if share.abs() > SHAPE_LENGTH_SHARE as f64 {
                    text.push_str("; check-data will warn");
                }
            }
            if outcome.off_stroke > 0 {
                text.push_str(&format!(
                    "; {} of {} cells off the drawn road",
                    outcome.off_stroke, outcome.path_cells
                ));
            }
            text
        }
        Err(why) => format!("{} to {}: no shape: {why}", outcome.from, outcome.to),
    }
}

/// Runs `road-shapes` with the arguments after it.
pub fn run(args: &[String]) -> i32 {
    let mut way = Way::Trace;
    let mut dry_run = false;
    let mut set_leagues = false;
    let mut dir = "data".to_string();
    let mut keys = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "trace" => way = Way::Trace,
            "draft" => way = Way::Draft,
            "--dry-run" => dry_run = true,
            "--set-leagues" => set_leagues = true,
            "--data" => match rest.next() {
                Some(d) => dir = d.clone(),
                None => {
                    eprintln!("--data needs a folder");
                    return 2;
                }
            },
            _ => keys.push(arg.clone()),
        }
    }
    if keys.len() % 2 != 0 {
        eprintln!("name each road by its two places: <from> <to>");
        return 2;
    }
    let roads: Vec<(String, String)> = if keys.is_empty() {
        SLICE_ROADS
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    } else {
        keys.chunks(2)
            .map(|pair| (pair[0].clone(), pair[1].clone()))
            .collect()
    };
    let dir = Path::new(&dir);
    let outcomes = match shapes(dir, way, &roads, dry_run, set_leagues) {
        Ok(outcomes) => outcomes,
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };
    let leagues_of = |o: &Outcome| {
        read_world_dir(&dir.join("world"))
            .ok()
            .and_then(|t| parse_world_file(&t).ok())
            .and_then(|f| {
                f.roads
                    .iter()
                    .find(|r| r.from == o.from && r.to == o.to)
                    .map(|r| r.leagues.leagues())
            })
    };
    for outcome in &outcomes {
        println!("{}", line(outcome, leagues_of(outcome)));
    }
    if dry_run {
        println!("(dry run: nothing written)");
    }
    i32::from(outcomes.iter().any(|o| o.shape.is_err()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn data() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
    }

    /// The slice roads the tool may lay: not one whose line on the ground is
    /// drawn by hand, as the low road's is through its gorge.
    fn slice() -> Vec<(String, String)> {
        let roads = committed_roads();
        let by_hand = |a: &str, b: &str| {
            let road = roads.iter().find(|r| r.from == a && r.to == b);
            road.is_some_and(|r| !r.line.is_empty())
        };
        SLICE_ROADS
            .iter()
            .filter(|(a, b)| !by_hand(a, b))
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    fn committed_roads() -> Vec<varif_core::RoadData> {
        parse_world_file(&read_world_dir(&data().join("world")).unwrap())
            .unwrap()
            .roads
    }

    /// The committed slice shapes are what the trace gives, and each trace
    /// keeps to the drawn road.
    #[test]
    fn the_committed_slice_shapes_are_what_the_trace_gives() {
        let outcomes = shapes(&data(), Way::Trace, &slice(), true, false).unwrap();
        let roads = committed_roads();
        for outcome in outcomes {
            assert!(
                outcome.off_stroke * 20 <= outcome.path_cells,
                "{} to {}: {} of {} cells off the drawn road",
                outcome.from,
                outcome.to,
                outcome.off_stroke,
                outcome.path_cells
            );
            let shape = outcome.shape.expect("the slice roads are all drawn");
            let road = roads
                .iter()
                .find(|r| r.from == outcome.from && r.to == outcome.to)
                .unwrap();
            assert!(
                road.shape == shape,
                "the shape of {} to {} differs from the trace; run `varif road-shapes` again",
                road.from,
                road.to
            );
        }
    }

    #[test]
    fn the_terrain_draft_finds_a_way_for_each_slice_road() {
        for outcome in shapes(&data(), Way::Draft, &slice(), true, false).unwrap() {
            let shape = outcome.shape.unwrap();
            assert!(shape.len() >= 2);
        }
    }

    /// A road named backwards still runs from its from, and a road that is
    /// not there is reported.
    #[test]
    fn a_road_named_backwards_still_runs_from_its_from() {
        let roads = vec![("sthepenhall".to_string(), "falls".to_string())];
        let outcome = &shapes(&data(), Way::Trace, &roads, true, false).unwrap()[0];
        assert_eq!(
            (outcome.from.as_str(), outcome.to.as_str()),
            ("falls", "sthepenhall")
        );
        let shape = outcome.shape.as_ref().unwrap();
        assert_eq!(shape[0], (1192, 1205));
        assert_eq!(*shape.last().unwrap(), (1117, 1303));

        // A road that is not there is reported.
        let roads = vec![("falls".to_string(), "atzhaim".to_string())];
        let outcome = &shapes(&data(), Way::Trace, &roads, true, false).unwrap()[0];
        assert!(outcome.shape.is_err());
    }

    /// `--set-leagues` gives a whole number of leagues, within half a league
    /// of the shape's own length.
    #[test]
    fn set_leagues_rounds_the_drawn_length_to_a_whole_league() {
        for road in committed_roads().iter().filter(|r| !r.shape.is_empty()) {
            let drawn = drawn_leagues(&road.shape);
            let exact = shape_distance(&road.shape).walk_minutes();
            assert!(drawn.whole_leagues().is_some());
            assert!(drawn.walk_minutes().abs_diff(exact) <= Distance::LEAGUE.walk_minutes() / 2);
        }
    }
}
