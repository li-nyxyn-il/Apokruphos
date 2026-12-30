//! Names for a town's stand-ins, until they have models (Casimir, 30 Dec
//! 2026: put placeholders in and label them for their towns).
//!
//! A small line under the talk prompt names what the party stands beside: a
//! building by its label ([`varif_core::Building`]), a wall by its town, and
//! otherwise the site it is on, all marked as placeholders. It takes no key
//! and no tap. PLACEHOLDER: it goes when the buildings have models.

use bevy::prelude::*;
use varif_core::{WorldCell, WorldGen};

use super::look::LookGate;
use super::params::GroundView;
use super::town_kit::{block_at, Block};
use crate::game::{GameSet, GameWorld};
use crate::render::hud::{INK, PANEL};

/// How near a building or a wall is named, in cells. PLACEHOLDER.
pub const BESIDE: i32 = 3;

/// How near a site with no building beside it is named, in cells.
/// PLACEHOLDER.
pub const AT_SITE: u32 = 8;

/// The line that names a stand-in.
#[derive(Component)]
pub struct TownLabel;

/// Adds the line to the 3D view.
pub(crate) fn build_town_labels(app: &mut App) {
    app.add_systems(Startup, spawn_label)
        .add_systems(Update, name_the_stand_in.in_set(GameSet::Presentation));
}

fn spawn_label(mut commands: Commands) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                bottom: Val::Percent(13.0),
                justify_content: JustifyContent::Center,
                ..default()
            },
            Name::new("Town label"),
        ))
        .with_child((
            Text::default(),
            TextFont::from_font_size(14.0),
            TextColor(INK),
            BackgroundColor(PANEL),
            Node {
                padding: UiRect::all(Val::Px(4.0)),
                display: Display::None,
                ..default()
            },
            TownLabel,
        ));
}

/// What stands beside `cell`: the nearest building or wall within [`BESIDE`]
/// cells, named with its town, which `place_name` gives.
pub fn stand_in(
    gen: &WorldGen,
    cell: WorldCell,
    place_name: impl Fn(&str) -> String,
) -> Option<String> {
    let town = gen.stamps.footprint(cell)?;
    let near = (-BESIDE..=BESIDE).flat_map(|dy| (-BESIDE..=BESIDE).map(move |dx| (dx, dy)));
    let block = near
        .filter_map(|(dx, dy)| Some((dx * dx + dy * dy, block_at(gen, cell.offset(dx, dy))?.1)))
        .min_by_key(|(distance, _)| *distance);
    let name = place_name(&town.place);
    if let Some((_, block)) = block {
        return Some(match block {
            Block::House(lot) => match town.building(lot) {
                Some(building) => building.label.clone(),
                None => format!("{name} house"),
            },
            Block::Wall => format!("{name} wall"),
        });
    }
    None
}

/// The site of the party's town within [`AT_SITE`] cells of `cell`.
fn site_near(game: &GameWorld, gen: &WorldGen, cell: WorldCell) -> Option<String> {
    let town = gen.stamps.footprint(cell)?;
    let at = town.local(cell)?;
    let place = game.0.places.iter().find(|p| p.key == town.place)?;
    let sites = place.sites.iter().filter_map(|site| {
        let to = town.sites.get(&site.key)?;
        Some((to.0.abs_diff(at.0).max(to.1.abs_diff(at.1)), site))
    });
    let (_, site) = sites
        .filter(|(distance, _)| *distance <= AT_SITE)
        .min_by_key(|(distance, _)| *distance)?;
    Some(format!("{} {}", place.name, site.name))
}

fn name_the_stand_in(
    gate: LookGate,
    game: Option<Res<GameWorld>>,
    ground: GroundView,
    mut last: Local<Option<WorldCell>>,
    mut lines: Query<(&mut Text, &mut Node), With<TownLabel>>,
) {
    let cell = ground
        .focus
        .as_deref()
        .map(|focus| focus.cell)
        .filter(|_| gate.may_look());
    if *last == cell {
        return;
    }
    *last = cell;
    let named = game.zip(ground.ground.as_deref()).zip(cell);
    let named = named.and_then(|((game, ground), cell)| {
        let name = |key: &str| {
            let place = game.0.places.iter().find(|place| place.key == key);
            place.map_or(key, |place| &place.name).to_string()
        };
        stand_in(&ground.gen, cell, name).or_else(|| site_near(&game, &ground.gen, cell))
    });
    for (mut text, mut node) in &mut lines {
        node.display = match &named {
            Some(name) => {
                text.0 = format!("Placeholder: {name}");
                Display::Flex
            }
            None => Display::None,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::FIRST_LEG;
    use crate::render::view3d::ground::tests::slice_ground;
    use varif_core::{parse_world_file, Building};

    #[test]
    fn a_stand_in_is_named_for_what_it_is_and_its_town() {
        // An inn painted on the small Sthepenhall, west of its forum.
        let mut file = parse_world_file(FIRST_LEG).unwrap();
        let town = file.towns.iter_mut().find(|t| t.place == "sthepenhall");
        let town = town.unwrap();
        for y in [2, 3] {
            town.walkable[y].replace_range(8..10, "ii");
        }
        let (label, storeys) = ("Sthepenhall inn".to_string(), Some(2));
        town.buildings.insert('i', Building { label, storeys });
        let world_cell = |cell| town.world_cell(cell);
        let cells = [(8, 5), (2, 2), (13, 5)].map(world_cell);
        let gen = WorldGen::new(1, &file, slice_ground().maps);
        let named = cells.map(|cell| stand_in(&gen, cell, |_| "Sthepenhall".to_string()));
        let named = named.each_ref().map(Option::as_deref);
        assert_eq!(
            named,
            [Some("Sthepenhall inn"), Some("Sthepenhall wall"), None]
        );
        // Out of town there is nothing to name.
        let far = cells[0].offset(0, 500);
        assert_eq!(stand_in(&gen, far, str::to_string), None);
    }
}
