//! The point of the map the player is making for, where it is no place: a
//! point just picked, or a mark on the map (Casimir, 29 Dec 2026).
//!
//! A point picked on the map is only a pin until the player keeps it
//! ([`HudAction::KeepMark`](super::travel::HudAction::KeepMark)): the party can
//! travel to it all the same, and nothing is left on the map after. A point
//! picked by sight ([`crate::render::view3d::sighting`]) is a mark at once. Any
//! mark can be rubbed out again, whoever made it
//! ([`HudAction::RubOut`](super::travel::HudAction::RubOut)).
//!
//! The marks themselves are the world's ([`varif_core::MapMark`]); only which
//! one is picked is kept here.

use bevy::prelude::*;
use varif_core::{
    new_mark_key, Command, Knowledge, MapMark, MarkedSpot, World as VarifWorld, WorldCell,
};

use super::travel::SelectedPlace;
use super::{GameWorld, WorldGeneration};

/// What is picked on the map that is no place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pin {
    /// A point the player picked and has not kept.
    Point { cell: WorldCell, name: String },
    /// A mark, by its key.
    Mark(String),
}

/// The point or mark the player has picked, if any. Never together with a
/// [`SelectedPlace`].
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct SelectedPin(pub Option<Pin>);

impl SelectedPin {
    /// Where it is.
    pub fn cell(&self, world: &VarifWorld) -> Option<WorldCell> {
        match self.0.as_ref()? {
            Pin::Point { cell, .. } => Some(*cell),
            Pin::Mark(key) => Some(world.known.marks.get(key)?.at.cell()),
        }
    }

    /// What it is called.
    pub fn name(&self, world: &VarifWorld) -> Option<String> {
        match self.0.as_ref()? {
            Pin::Point { name, .. } => Some(name.clone()),
            Pin::Mark(key) => Some(world.known.marks.get(key)?.name.clone()),
        }
    }

    /// Whether this mark is the one picked.
    pub fn is_mark(&self, key: &str) -> bool {
        matches!(&self.0, Some(Pin::Mark(picked)) if picked == key)
    }
}

/// The command that puts a mark called `name` on the map at `cell`, and the
/// pin that picks it.
pub fn keep(world: &VarifWorld, cell: WorldCell, name: String) -> (Command, Pin) {
    let key = new_mark_key(&world.known.marks);
    let mark = MapMark {
        key: key.clone(),
        name,
        at: MarkedSpot::Cell(cell),
    };
    let command = Command::Reveal {
        knowledge: Knowledge::Mark(mark),
    };
    (command, Pin::Mark(key))
}

/// Cells in a league: an hour's walk on a road.
const CELLS_PER_LEAGUE: f64 = 2400.0;

/// What a point is called for want of a better name: how far it is from a
/// place and which way. `(dx, dy)` is the way from the place in cells, x east
/// and y south. PLACEHOLDER words.
pub fn bearing_name(place: &str, (dx, dy): (f64, f64)) -> String {
    const POINTS: [&str; 8] = [
        "north",
        "northeast",
        "east",
        "southeast",
        "south",
        "southwest",
        "west",
        "northwest",
    ];
    let turn = dx.atan2(-dy).to_degrees().rem_euclid(360.0);
    let point = POINTS[((turn + 22.5) / 45.0) as usize % 8];
    match (dx.hypot(dy) / CELLS_PER_LEAGUE).round() as u64 {
        0 => format!("just {point} of {place}"),
        1 => format!("a league {point} of {place}"),
        leagues => format!("{leagues} leagues {point} of {place}"),
    }
}

/// Lets go of a pin when a place is picked instead, when its mark is gone, and
/// in another world.
pub(super) fn let_go_of_the_pin(
    game: Res<GameWorld>,
    generation: Option<Res<WorldGeneration>>,
    selected: Res<SelectedPlace>,
    mut pin: ResMut<SelectedPin>,
) {
    let new_world = generation.is_some_and(|generation| generation.is_changed());
    let place = selected.is_changed() && selected.0.is_some();
    if pin.0.is_some() && (new_world || place || pin.cell(&game.0).is_none()) {
        pin.0 = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::first_leg;

    #[test]
    fn a_point_is_named_by_how_far_and_which_way_it_is() {
        let league = CELLS_PER_LEAGUE;
        let named = |dx, dy| bearing_name("Sthepenhall", (dx, dy));
        assert_eq!(named(0.0, -10.0), "just north of Sthepenhall");
        assert_eq!(named(league, 0.0), "a league east of Sthepenhall");
        assert_eq!(
            named(-3.0 * league, 3.0 * league),
            "4 leagues southwest of Sthepenhall"
        );
    }

    #[test]
    fn a_pin_that_is_kept_picks_the_mark_it_became() {
        let mut world = first_leg();
        let cell = WorldCell::new(1_000, 2_000);
        let (command, pin) = keep(&world, cell, "a lone peak".into());
        world.apply(command).unwrap();
        let pin = SelectedPin(Some(pin));
        assert_eq!(pin.cell(&world), Some(cell));
        assert_eq!(pin.name(&world).as_deref(), Some("a lone peak"));
        let Some(Pin::Mark(key)) = pin.0.clone() else {
            panic!("a mark is picked");
        };
        assert!(pin.is_mark(&key));
        world.apply(Command::Unmark { key }).unwrap();
        assert_eq!(pin.cell(&world), None);
    }
}
