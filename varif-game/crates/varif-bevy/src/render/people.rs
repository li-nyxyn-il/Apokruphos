//! The people of the party's town in the town view: a figure for each NPC
//! the core puts there, walking where the core walks them (design, "Inside
//! a place", view side, and "Schedule visuals").
//!
//! The core owns where everyone stands. A figure only follows it: standing
//! on the cell of the site the schedule names, or along the walk the core
//! has the NPC on when their span changes, smoothed between game seconds as
//! the party's figure is.

use std::collections::BTreeSet;

use bevy::prelude::*;
use varif_core::{PersonId, PlaceId, World as VarifWorld};

use super::town::{
    figure_transform, standing_figure, stroll_step, walk_along, Goal, Stroll, TownRoot,
};
use crate::game::clock::ClockCarry;
use crate::game::{GameSet, GameWorld, PersonRef};

/// An NPC's figure in the town view. It carries a [`PersonRef`] too.
#[derive(Component)]
pub struct TownNpc;

/// The placeholder colour of an NPC, beside the party's red. ASSUMPTION:
/// until Iyve's sprites.
const NPC_COLOUR: Color = Color::srgb(0.32, 0.42, 0.66);

/// The people in the party's town: drawn, walking, and talked to.
pub struct PeoplePlugin;

impl Plugin for PeoplePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (place_people, walk_people)
                .chain()
                .in_set(GameSet::Presentation)
                .after(super::town::build_town)
                .run_if(resource_exists::<GameWorld>),
        );
    }
}

/// Where the core has an NPC on the grid of the place they are in: along
/// their walk, or standing on their cell. `None` off any grid.
pub fn npc_goal(world: &VarifWorld, id: PersonId, carry_ms: u128) -> Option<Goal> {
    if let Some(walk) = world.npc_walks.get(&id) {
        return Some(Goal::Walking {
            path: walk.path.clone(),
            along: walk_along(world, walk, carry_ms),
        });
    }
    world.npc_cell(id).map(Goal::Standing)
}

/// The NPCs the core puts on the grid of `place` now: not in the party,
/// where their schedules say, and on a cell or a walk.
pub fn people_in_town(world: &VarifWorld, place: PlaceId) -> BTreeSet<PersonId> {
    (0..world.people.len())
        .map(|index| PersonId(index as u32))
        .filter(|id| {
            world.person(*id).is_some_and(|person| !person.in_party)
                && world.current_site(*id).is_some_and(|(at, _)| at == place)
                && world.npc_pos(*id).is_some()
        })
        .collect()
}

/// Spawns a figure for each NPC the core puts in the drawn town, and
/// despawns the figures of those it no longer does. A figure that comes in
/// mid-walk starts where the core has the NPC.
fn place_people(
    mut commands: Commands,
    game: Res<GameWorld>,
    roots: Query<(Entity, &TownRoot)>,
    figures: Query<(Entity, &PersonRef, &ChildOf), With<TownNpc>>,
) {
    let world = &game.0;
    for (root_entity, root) in &roots {
        let Some(grid) = world.place(root.0).and_then(|place| place.grid.as_ref()) else {
            continue;
        };
        let wanted = people_in_town(world, root.0);
        let mut drawn = BTreeSet::new();
        for (entity, person, parent) in &figures {
            if parent.parent() != root_entity {
                continue;
            }
            if !(wanted.contains(&person.0) && drawn.insert(person.0)) {
                commands.entity(entity).despawn();
            }
        }
        for id in wanted.difference(&drawn) {
            let Some(goal) = npc_goal(world, *id, 0) else {
                continue;
            };
            commands.entity(root_entity).with_child((
                standing_figure(NPC_COLOUR, Stroll::on(&goal), grid),
                TownNpc,
                PersonRef(*id),
            ));
        }
    }
}

/// Walks each NPC's figure toward where the core has them, at the pace the
/// party's figure keeps.
fn walk_people(
    game: Res<GameWorld>,
    time: Res<Time>,
    carry: Option<Res<ClockCarry>>,
    roots: Query<&TownRoot>,
    mut figures: Query<(&ChildOf, &PersonRef, &mut Stroll, &mut Transform), With<TownNpc>>,
) {
    let world = &game.0;
    let carry = carry.map_or(0, |carry| carry.0);
    let step = stroll_step(world, time.delta_secs());
    for (parent, person, mut stroll, mut transform) in &mut figures {
        let Ok(root) = roots.get(parent.parent()) else {
            continue;
        };
        let Some(grid) = world.place(root.0).and_then(|place| place.grid.as_ref()) else {
            continue;
        };
        let Some(goal) = npc_goal(world, person.0, carry) else {
            continue;
        };
        stroll.follow(grid, &goal, step);
        let wanted = figure_transform(&stroll, grid);
        if *transform != wanted {
            *transform = wanted;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::GameCommand;
    use crate::render::town::view::{core, count, run, town_app};
    use std::collections::BTreeMap;
    use varif_core::{Command, SUBCELLS_PER_CELL};

    fn person(world: &VarifWorld, key: &str) -> PersonId {
        let index = world.people.iter().position(|p| p.key == key).unwrap();
        PersonId(index as u32)
    }

    /// The party at Yhlgrym's gate, with the town drawn.
    fn in_yhlgrym() -> App {
        let mut app = town_app();
        let yhlgrym = core(&app).find_place("yhlgrym").unwrap();
        let world = &mut app.world_mut().resource_mut::<GameWorld>().0;
        world.party_at = yhlgrym;
        world.party_site = None;
        world.party_pos = None;
        run(&mut app, 3);
        app
    }

    /// Each NPC figure's person and fractional cell.
    fn npc_figures(app: &mut App) -> BTreeMap<PersonId, Vec2> {
        let world = app.world_mut();
        world
            .query_filtered::<(&PersonRef, &Stroll), With<TownNpc>>()
            .iter(world)
            .map(|(person, stroll)| (person.0, stroll.point()))
            .collect()
    }

    /// Everyone the core puts on the grid of the party's place, and where.
    fn on_the_grid(world: &VarifWorld) -> BTreeMap<PersonId, Vec2> {
        let unit = SUBCELLS_PER_CELL as f32;
        (0..world.people.len())
            .map(|index| PersonId(index as u32))
            .filter(|id| {
                let person = world.person(*id).unwrap();
                !person.in_party
                    && world
                        .current_site(*id)
                        .is_some_and(|(place, _)| place == world.party_at)
            })
            .filter_map(|id| {
                let pos = world.npc_pos(id)?;
                Some((id, Vec2::new(pos.x as f32 / unit, pos.y as f32 / unit)))
            })
            .collect()
    }

    fn cell(cell: (u32, u32)) -> Vec2 {
        Vec2::new(cell.0 as f32, cell.1 as f32)
    }

    #[test]
    fn everyone_the_core_puts_in_the_town_has_a_figure_where_it_puts_them() {
        let mut app = in_yhlgrym();
        let world = core(&app);
        let wanted = on_the_grid(world);
        assert!(wanted.contains_key(&person(world, "bren")), "{wanted:?}");
        assert_eq!(npc_figures(&mut app), wanted);
    }

    #[test]
    fn bren_stands_at_the_site_his_schedule_names_for_the_hour() {
        let mut app = in_yhlgrym();
        let world = core(&app);
        let bren = person(world, "bren");
        let span = world
            .person(bren)
            .unwrap()
            .schedule
            .at(world.absolute_hour())
            .unwrap();
        let site_cell = world
            .place(span.place)
            .unwrap()
            .site_cell(span.site.unwrap())
            .unwrap();
        assert_eq!(npc_figures(&mut app)[&bren], cell(site_cell));
    }

    #[test]
    fn a_figure_walks_to_where_the_schedule_sends_its_person_next() {
        let mut app = in_yhlgrym();
        let bren = person(core(&app), "bren");
        let from = core(&app).npc_cell(bren).unwrap();
        // Turn-based, wait an hour at a time until Bren's span changes.
        for _ in 0..24 {
            app.world_mut()
                .write_message(GameCommand(Command::Wait { hours: 1 }));
            run(&mut app, 1);
            if core(&app).npc_cell(bren) != Some(from) {
                break;
            }
        }
        let to = core(&app).npc_cell(bren).unwrap();
        assert_ne!(to, from, "Bren never moved");
        let mut between = false;
        for _ in 0..40 {
            run(&mut app, 1);
            let at = npc_figures(&mut app)[&bren];
            between |= at != cell(from) && at != cell(to);
        }
        assert!(between, "the figure jumped instead of walking");
        assert_eq!(npc_figures(&mut app)[&bren], cell(to));
    }

    #[test]
    fn leaving_the_town_takes_its_people_away() {
        let mut app = in_yhlgrym();
        assert!(count::<TownNpc>(&mut app) > 0);
        let atzhaim = core(&app).find_place("atzhaim").unwrap();
        app.world_mut().resource_mut::<GameWorld>().0.party_at = atzhaim;
        run(&mut app, 3);
        assert_eq!(count::<TownNpc>(&mut app), 0);
    }
}
