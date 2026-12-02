//! Data checks that warn without refusing the data.
//!
//! Errors are refused by the loader (see [`crate::DataError`]). These are
//! things the author should look at but that a game can still be played
//! with: a place no road reaches, a gate facing a place with no road to it, a
//! person whose stored post is not where their schedule puts them, and gaps
//! in the map layout. `varif check-data` prints them, and fails on them only
//! with `--strict`.

use crate::data::DataError;
use crate::ids::PlaceId;
use crate::world::{SiteKind, World};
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
}

impl fmt::Display for DataWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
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
        }
    }
}

/// The warnings for a loaded world, in a fixed order: unreachable places,
/// then gates, then people.
pub fn world_warnings(world: &World) -> Vec<DataWarning> {
    let mut warnings = Vec::new();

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

    warnings
}

/// The warnings for a map layout file (place key to pixel position) against
/// a world, with the map image `width` by `height` pixels. A layout that
/// cannot be read is an error.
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
    Ok(warnings)
}
