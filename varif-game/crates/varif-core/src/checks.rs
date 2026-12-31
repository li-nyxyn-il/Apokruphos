//! Data checks that warn without refusing the data.
//!
//! Errors are refused by the loader (see [`crate::DataError`]). These are
//! things the author should look at but that a game can still be played
//! with: a place no road reaches, a gate facing a place with no road to it, a
//! person whose stored post is not where their schedule puts them, and gaps
//! in the map layout. `varif check-data` prints them, and fails on them only
//! with `--strict`.

use crate::character::EffectPayload;
use crate::data::{DataError, RoadData};
use crate::dialogue::{Action, Condition};
use crate::ids::PlaceId;
use crate::knowledge::Knowledge;
use crate::road_shape::{shape_distance, shape_strays, SHAPE_LENGTH_SHARE};
use crate::space::CELLS_PER_MAP_CELL;
use crate::world::{Person, SiteKind, World};
use std::collections::BTreeMap;
use std::fmt;

/// Something in the data worth a look that does not stop it loading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DataWarning {
    /// No chain of roads leads from the start to this place, and it is not
    /// marked `unconnected`.
    Unreachable { place: String },
    /// A gate faces a place that no road joins to the gate's own place.
    GateFacesNoRoad {
        place: String,
        gate: String,
        faces: String,
    },
    /// A person's stored place and site are not where their schedule puts
    /// them at the start hour.
    PostDiffersFromSchedule { person: String },
    /// The map layout gives this place no position.
    NoMapPosition { place: String },
    /// The map layout puts this place outside the map image.
    OffTheMap { place: String, x: i64, y: i64 },
    /// No part of a town grid is in its place's map cell: the grid would
    /// stand somewhere else in the world than the place's dot on the map.
    TownOffItsMapCell {
        place: String,
        origin: (i32, i32),
        map_cell: (i32, i32),
        laid_at: (i64, i64),
    },
    /// A person's dialogue or items name a crossing no road has, so the
    /// reveal would be refused.
    UnknownCrossing { person: String, crossing: String },
    /// A faction's parent is not of the kind its own kind expects: a county
    /// under something other than a province, and so on.
    UnexpectedParentKind {
        faction: String,
        parent: String,
        expected: &'static str,
    },
    /// A road's shape is longer or shorter than its `leagues` by more than
    /// [`SHAPE_LENGTH_SHARE`] percent. Lengths are in walk-minutes (60 to a
    /// league).
    ShapeLengthDiffers {
        from: String,
        to: String,
        shape_minutes: u32,
        leagues_minutes: u32,
    },
    /// A road's shape does not start (or end) on its place's position in the
    /// map layout.
    ShapeEndOffItsPlace {
        from: String,
        to: String,
        place: String,
        end: (i32, i32),
        laid_at: (i64, i64),
    },
}

impl fmt::Display for DataWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DataWarning::UnexpectedParentKind {
                faction,
                parent,
                expected,
            } => write!(
                f,
                "the faction \"{faction}\" has the parent \"{parent}\", which is not a {expected}"
            ),
            DataWarning::Unreachable { place } => write!(
                f,
                "no road reaches \"{place}\" from the start; add a road or mark it unconnected"
            ),
            DataWarning::GateFacesNoRoad { place, gate, faces } => write!(
                f,
                "the {gate} of \"{place}\" faces \"{faces}\", but no road joins the two"
            ),
            DataWarning::PostDiffersFromSchedule { person } => write!(
                f,
                "{person} is stored at a different place or site from where their schedule puts them at the start"
            ),
            DataWarning::NoMapPosition { place } => {
                write!(f, "the map layout gives \"{place}\" no position")
            }
            DataWarning::OffTheMap { place, x, y } => {
                write!(f, "the map layout puts \"{place}\" at ({x}, {y}), off the map")
            }
            DataWarning::TownOffItsMapCell {
                place,
                origin,
                map_cell,
                laid_at,
            } => write!(
                f,
                "the town grid of \"{place}\" has its origin ({}, {}) in map cell ({}, {}), but the map layout puts the place at ({}, {}); move the place on the map, or the town ({CELLS_PER_MAP_CELL} cells to a map cell)",
                origin.0, origin.1, map_cell.0, map_cell.1, laid_at.0, laid_at.1
            ),
            DataWarning::ShapeLengthDiffers {
                from,
                to,
                shape_minutes,
                leagues_minutes,
            } => write!(
                f,
                "the shape of the road from \"{from}\" to \"{to}\" is {} leagues long, but the road is {} leagues: more than {SHAPE_LENGTH_SHARE}% apart",
                leagues_text(*shape_minutes),
                leagues_text(*leagues_minutes)
            ),
            DataWarning::ShapeEndOffItsPlace {
                from,
                to,
                place,
                end,
                laid_at,
            } => write!(
                f,
                "the shape of the road from \"{from}\" to \"{to}\" ends at ({}, {}), but the map layout puts \"{place}\" at ({}, {})",
                end.0, end.1, laid_at.0, laid_at.1
            ),
            DataWarning::UnknownCrossing { person, crossing } => write!(
                f,
                "{person} names the crossing \"{crossing}\", which no road has"
            ),
        }
    }
}

/// The warnings for a loaded world, in a fixed order: unreachable places,
/// then gates, then people.
pub fn world_warnings(world: &World) -> Vec<DataWarning> {
    let mut warnings = Vec::new();

    for faction in &world.factions {
        let (Some(parent), Some(expected)) = (&faction.parent, faction.kind.expected_parent())
        else {
            continue;
        };
        if world.faction(parent).is_some_and(|p| p.kind != expected) {
            warnings.push(DataWarning::UnexpectedParentKind {
                faction: faction.id.key().to_string(),
                parent: parent.key().to_string(),
                expected: expected.name(),
            });
        }
    }

    let reached: Vec<PlaceId> = world
        .reachable(world.party_at)
        .iter()
        .map(|route| route.to)
        .collect();
    for (index, place) in world.places.iter().enumerate() {
        let id = PlaceId(index as u32);
        if id != world.party_at && !place.unconnected && !reached.contains(&id) {
            warnings.push(DataWarning::Unreachable {
                place: place.key.clone(),
            });
        }
    }

    for (index, place) in world.places.iter().enumerate() {
        let here = PlaceId(index as u32);
        for site in place.sites.iter().filter(|s| s.kind == SiteKind::Gate) {
            for faces in &site.faces {
                let joined = world
                    .places
                    .iter()
                    .position(|p| &p.key == faces)
                    .is_some_and(|i| world.road_between(here, PlaceId(i as u32)).is_some());
                if !joined {
                    warnings.push(DataWarning::GateFacesNoRoad {
                        place: place.key.clone(),
                        gate: site.key.clone(),
                        faces: faces.clone(),
                    });
                }
            }
        }
    }

    let hour = world.absolute_hour();
    for person in &world.people {
        if person.in_party {
            continue;
        }
        let Some(at) = person.schedule.at(hour) else {
            continue;
        };
        if at.on_the_road.is_some() || at.place != person.at || at.site != person.site {
            warnings.push(DataWarning::PostDiffersFromSchedule {
                person: person.key.clone(),
            });
        }
    }

    for person in &world.people {
        for crossing in crossings_named(person) {
            if world.crossing(crossing).is_none() {
                warnings.push(DataWarning::UnknownCrossing {
                    person: person.key.clone(),
                    crossing: crossing.to_string(),
                });
            }
        }
    }

    warnings
}

/// The crossing keys a person's dialogue tree and items name, in tree
/// order, then pack and worn items.
fn crossings_named(person: &Person) -> Vec<&str> {
    let mut named = Vec::new();
    if let Some(tree) = &person.tree {
        for entry in &tree.entries {
            condition_crossings(&entry.when, &mut named);
        }
        for choice in tree.nodes.iter().flat_map(|node| &node.choices) {
            condition_crossings(&choice.when, &mut named);
            for action in &choice.actions {
                if let Action::Reveal(Knowledge::Crossing(key)) = action {
                    named.push(key.as_str());
                }
            }
        }
    }
    if let Some(sheet) = &person.sheet {
        let worn = sheet.equipped.iter().map(|worn| &worn.item);
        for item in sheet.inventory.iter().chain(worn) {
            for effect in &item.effects {
                if let EffectPayload::Reveal(Knowledge::Crossing(key)) = &effect.payload {
                    named.push(key.as_str());
                }
            }
        }
    }
    named
}

fn condition_crossings<'a>(condition: &'a Condition, named: &mut Vec<&'a str>) {
    match condition {
        Condition::All(inner) | Condition::Any(inner) => {
            for condition in inner {
                condition_crossings(condition, named);
            }
        }
        Condition::Not(inner) => condition_crossings(inner, named),
        Condition::Knows(Knowledge::Crossing(key)) => named.push(key.as_str()),
        _ => {}
    }
}

/// The warnings for a map layout file (place key to pixel position) against
/// a world, with the map image `width` by `height` pixels: places with no
/// position or off the map, then town grids that do not reach
/// their place's map cell. A layout that cannot be read is an error.
pub fn map_layout_warnings(
    world: &World,
    layout: &str,
    width: u32,
    height: u32,
) -> Result<Vec<DataWarning>, DataError> {
    let placed = parse_map_layout(layout)?;
    let mut warnings = Vec::new();
    for place in &world.places {
        match placed.get(&place.key) {
            None => warnings.push(DataWarning::NoMapPosition {
                place: place.key.clone(),
            }),
            Some(&(x, y)) if x < 0 || y < 0 || x >= i64::from(width) || y >= i64::from(height) => {
                warnings.push(DataWarning::OffTheMap {
                    place: place.key.clone(),
                    x,
                    y,
                })
            }
            Some(_) => {}
        }
    }
    for place in &world.places {
        let (Some(grid), Some(&laid_at)) = (&place.grid, placed.get(&place.key)) else {
            continue;
        };
        // A town reaches past the edges of a map cell, and its region may
        // have been pulled either way.
        let far = (grid.width() as i32 - 1, grid.depth() as i32 - 1);
        let (cell, last) = (
            grid.origin_cell().map_cell(),
            grid.origin_cell().offset(far.0, far.1).map_cell(),
        );
        let over = (i64::from(cell.x)..=i64::from(last.x)).contains(&laid_at.0)
            && (i64::from(cell.y)..=i64::from(last.y)).contains(&laid_at.1);
        if !over {
            warnings.push(DataWarning::TownOffItsMapCell {
                place: place.key.clone(),
                origin: grid.origin,
                map_cell: (cell.x, cell.y),
                laid_at,
            });
        }
    }
    Ok(warnings)
}

/// Reads a map layout file: each place's key and its pixel position on the
/// strategic map.
pub fn parse_map_layout(layout: &str) -> Result<BTreeMap<String, (i64, i64)>, DataError> {
    ron::from_str(layout).map_err(|e| DataError::LayoutParse(e.to_string()))
}

/// Walk-minutes as leagues to one decimal place.
fn leagues_text(minutes: u32) -> String {
    let tenths = (u64::from(minutes) * 10 + 30) / 60;
    format!("{}.{}", tenths / 10, tenths % 10)
}

/// The warnings for the roads' shapes, in road order: a shape whose length
/// strays from the road's `leagues` by more than [`SHAPE_LENGTH_SHARE`]
/// percent, and, when the map layout (place key to pixel position) is given,
/// a shape whose first or last point is not its place's position. Roads
/// with no shape are skipped.
pub fn road_shape_warnings(
    roads: &[RoadData],
    layout: Option<&str>,
) -> Result<Vec<DataWarning>, DataError> {
    let placed = layout.map(parse_map_layout).transpose()?;
    let mut warnings = Vec::new();
    for road in roads.iter().filter(|road| road.shape.len() >= 2) {
        // A road drawn by hand winds far more than its picture on the map.
        if road.line.is_empty() && shape_strays(&road.shape, road.leagues) {
            warnings.push(DataWarning::ShapeLengthDiffers {
                from: road.from.clone(),
                to: road.to.clone(),
                shape_minutes: shape_distance(&road.shape).walk_minutes(),
                leagues_minutes: road.leagues.walk_minutes(),
            });
        }
        let Some(placed) = &placed else {
            continue;
        };
        let ends = [
            (&road.from, road.shape[0]),
            (&road.to, road.shape[road.shape.len() - 1]),
        ];
        for (place, end) in ends {
            let Some(&laid_at) = placed.get(place) else {
                continue;
            };
            if (i64::from(end.0), i64::from(end.1)) != laid_at {
                warnings.push(DataWarning::ShapeEndOffItsPlace {
                    from: road.from.clone(),
                    to: road.to.clone(),
                    place: place.clone(),
                    end,
                    laid_at,
                });
            }
        }
    }
    Ok(warnings)
}
