//! The real world data, joined from the files in `data/world` at compile time,
//! for the tests that play it.

/// The world file of `data/world`, as the game reads it.
pub const FIRST_LEG: &str = varif_core::world_text!(
    include_str!("../../../../data/world/start.ron"),
    include_str!("../../../../data/world/regions.ron"),
    include_str!("../../../../data/world/places.ron"),
    include_str!("../../../../data/world/roads.ron"),
    include_str!("../../../../data/world/cast.ron"),
    include_str!("../../../../data/world/dialogue.ron"),
    include_str!("../../../../data/world/towns.ron"),
);
