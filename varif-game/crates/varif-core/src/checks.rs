//! Data checks that warn without refusing the data.
//!
//! Errors are refused by the loader (see [`crate::DataError`]). These are
//! things the author should look at but that a game can still be played
//! with: a place no road reaches, a gate facing a place with no road to it, a
//! person whose stored post is not where their schedule puts them, and gaps
//! in the map layout. `varif check-data` prints them, and fails on them only
//! with `--strict`.

use crate::character::EffectPayload;
use crate::data::DataError;
use crate::dialogue::{Action, Condition};
use crate::ids::PlaceId;
use crate::knowledge::Knowledge;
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
    /// A town grid's origin is not in its place's map cell: the grid would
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
                "the town grid of \"{place}\" has its origin ({}, {}) in map cell ({}, {}), but the map layout puts the place at ({}, {}); set the origin to the layout position times {CELLS_PER_MAP_CELL}",
                origin.0, origin.1, map_cell.0, map_cell.1, laid_at.0, laid_at.1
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
/// position or off the map, then town grids whose origin is not in their
/// place's map cell. A layout that cannot be read is an error.
pub fn map_layout_warnings(
    world: &World,
    layout: &str,
    width: u32,
    height: u32,
) -> Result<Vec<DataWarning>, DataError> {
    let placed: BTreeMap<String, (i64, i64)> =
        ron::from_str(layout).map_err(|e| DataError::LayoutParse(e.to_string()))?;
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
        let cell = grid.origin_cell().map_cell();
        if (i64::from(cell.x), i64::from(cell.y)) != laid_at {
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
