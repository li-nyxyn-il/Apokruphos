//! The people of the party's town in the town view: a figure for each NPC
//! the core puts there, walking where the core walks them (design, "Inside
//! a place", view side, and "Schedule visuals").
//!
//! The core owns where everyone stands. A figure only follows it: standing
//! or sauntering round the site the schedule names ([`varif_core::idle`]), or
//! along the walk the core has the NPC on when their span changes, smoothed
//! between game seconds as the party's figure is.

use std::collections::BTreeSet;

use bevy::prelude::*;
use varif_core::combat::{Outcome, Side};
use varif_core::town::TownGrid;
use varif_core::{
    Command, Event, PersonId, PlaceId, TimeMode, TownWalk, World as VarifWorld,
    SAUNTER_CELLS_PER_MINUTE, SUBCELLS_PER_CELL,
};

use super::town::{
    figure_transform, standing_figure, stroll_step, walk_along, Goal, Stroll, TownFigure, TownRoot,
    FIGURE_LIFT, FIGURE_SIZE,
};
use crate::game::clock::ClockCarry;
use crate::game::travel::HudNote;
use crate::game::{CommandRefused, CoreEvent, GameCommand, GameSet, GameWorld, PersonRef};

/// An NPC's figure in the town view. It carries a [`PersonRef`] too.
#[derive(Component)]
pub struct TownNpc;

/// The placeholder colour of an NPC, beside the party's red. ASSUMPTION:
/// until Iyve's sprites.
const NPC_COLOUR: Color = Color::srgb(0.32, 0.42, 0.66);

/// How far an NPC's figure is lifted above its cell's block: a little less
/// than the party's, so the party's figure shows over anyone on its cell,
/// as on arriving at a gate where the warden stands.
pub const NPC_LIFT: f32 = FIGURE_LIFT * 0.6;

/// Someone the player tapped to talk to, while the party walks over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Talk {
    pub person: PersonId,
    /// Walks ordered toward them so far.
    pub tries: u32,
}

/// The talk the party is on its way to, if any.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PendingTalk(pub Option<Talk>);

/// The NPC a tap at `point`, relative to the town's root, lands on, given
/// each figure's person and its feet: the nearest the camera of those whose
/// figure covers the point, or else whoever the core has on `cell`, the
/// cell under the tap.
pub fn npc_under(
    world: &VarifWorld,
    point: Vec2,
    cell: Option<(u32, u32)>,
    figures: impl IntoIterator<Item = (PersonId, Vec3)>,
) -> Option<PersonId> {
    let figures: Vec<(PersonId, Vec3)> = figures.into_iter().collect();
    // A pixel of slack around the shape, for the rim and a fingertip.
    let half = FIGURE_SIZE.x / 2.0 + 1.0;
    let on_figure = figures
        .iter()
        .filter(|(_, feet)| {
            (point.x - feet.x).abs() <= half
                && point.y >= feet.y - 1.0
                && point.y <= feet.y + FIGURE_SIZE.y + 1.0
        })
        .max_by(|a, b| a.1.z.total_cmp(&b.1.z))
        .map(|(id, _)| *id);
    on_figure.or_else(|| {
        let cell = cell?;
        figures
            .iter()
            .map(|(id, _)| *id)
            .find(|id| world.npc_cell(*id) == Some(cell))
    })
}

/// The cell to walk to so as to stand beside an NPC on `npc`: the first on
/// the grid's path from `from` that is next to them, counting a diagonal.
/// ASSUMPTION: beside them, not on top of them, though NPCs block no cell.
pub fn approach_cell(grid: &TownGrid, from: (u32, u32), npc: (u32, u32)) -> Option<(u32, u32)> {
    let beside = |cell: &(u32, u32)| cell.0.abs_diff(npc.0).max(cell.1.abs_diff(npc.1)) <= 1;
    grid.path(from, npc)?.into_iter().find(beside)
}

/// How many walks the party makes toward someone who keeps walking off
/// before it gives up. ASSUMPTION.
pub const MOST_APPROACHES: u32 = 3;

/// Walks the party over to the NPC in [`PendingTalk`], then talks to them.
///
/// The talk waits until the party has stopped: in the core, since the
/// real-time clock walks on through a conversation, and on screen, so the
/// figure is beside them when it opens. A walk under way when the tap came
/// is turned toward them at once. Someone who has walked off by the time
/// the party arrives is followed again, up to [`MOST_APPROACHES`] walks.
/// The talk is dropped when a command is refused, when a conversation
/// opens, or when they or the party leave the town.
#[allow(clippy::too_many_arguments)]
fn approach_and_talk(
    game: Res<GameWorld>,
    mut pending: ResMut<PendingTalk>,
    mut refused: MessageReader<CommandRefused>,
    figures: Query<&Stroll, With<TownFigure>>,
    mut note: ResMut<HudNote>,
    mut commands: MessageWriter<GameCommand>,
) {
    let refusals = refused.read().count();
    let Some(talk) = pending.0 else {
        return;
    };
    let world = &game.0;
    let place = world.place(world.party_at);
    let grid = place.and_then(|place| place.grid.as_ref());
    let present = people_in_town(world, world.party_at).contains(&talk.person);
    let (Some(place), Some(grid), true, None, 0) =
        (place, grid, present, world.conversation, refusals)
    else {
        pending.0 = None;
        return;
    };
    let walking = world.town_walk.is_some();
    if walking && talk.tries > 0 {
        return;
    }
    let still = figures.iter().all(|stroll| !stroll.moving());
    if !walking && !still {
        return;
    }
    if !walking && world.nearby_npcs().contains(&talk.person) {
        commands.write(GameCommand(Command::Interact {
            person: talk.person,
        }));
        pending.0 = None;
        return;
    }
    let name = || world.person(talk.person).map_or("?", |p| p.name.as_str());
    let from = world
        .party_cell()
        .or_else(|| place.gate_for(None).and_then(|gate| place.site_cell(gate)));
    let to = world.npc_cell(talk.person);
    let beside = from
        .zip(to)
        .and_then(|(from, to)| approach_cell(grid, from, to));
    match beside {
        Some(cell) if talk.tries < MOST_APPROACHES => {
            commands.write(GameCommand(Command::MoveTo { cell }));
            pending.0 = Some(Talk {
                tries: talk.tries + 1,
                ..talk
            });
        }
        _ => {
            note.0 = Some(format!("Could not reach {}.", name()));
            pending.0 = None;
        }
    }
}

/// Says on the HUD what came of a talk that did not open, and how the fight
/// it led to ended. The fight itself is on the fight screen.
pub(crate) fn note_talks(
    game: Res<GameWorld>,
    mut events: MessageReader<CoreEvent>,
    mut note: ResMut<HudNote>,
) {
    for CoreEvent(event) in events.read() {
        match event {
            Event::TooHostileToTalk { person, .. } => {
                let name = game.0.person(*person).map_or("?", |p| p.name.as_str());
                note.0 = Some(format!("{name} will not talk, and attacks."));
            }
            Event::BloodPricePaid { .. } => {
                note.0 = Some(varif_core::text::event_line(&game.0, event));
            }
            Event::FightEnded { outcome, .. } => {
                let how = match outcome {
                    Outcome::Won(side) if *side == Side::PARTY => "The party wins the fight.",
                    Outcome::Won(_) => "The party loses the fight.",
                    Outcome::NobodyStanding => "Nobody is left standing.",
                };
                note.0 = Some(match note.0.take() {
                    Some(before) => format!("{before} {how}"),
                    None => how.to_string(),
                });
            }
            _ => {}
        }
    }
}

/// The people in the party's town: drawn, walking, and talked to.
pub struct PeoplePlugin;

impl Plugin for PeoplePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PendingTalk>()
            .init_resource::<HudNote>()
            .add_systems(
                Update,
                approach_and_talk
                    .in_set(GameSet::Input)
                    .after(super::town::tap_cells)
                    .run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                note_talks
                    .in_set(GameSet::Sync)
                    .after(crate::game::travel::note_outcomes)
                    .run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                (place_people, walk_people)
                    .chain()
                    .in_set(GameSet::Presentation)
                    .after(super::town::TownBuilt)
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
    if let Some(walk) = world.idle_walk(id) {
        return Some(Goal::Walking {
            along: saunter_along(world, &walk, carry_ms),
            path: walk.path,
        });
    }
    world.npc_cell(id).map(Goal::Standing)
}

/// How far along `walk` someone idling is, in cells, counting the real time
/// not yet a second as [`walk_along`] does. People idle at the clock's scale
/// in real time, and at 1× while the turn-based clock waits.
fn saunter_along(world: &VarifWorld, walk: &TownWalk, carry_ms: u128) -> f32 {
    let along = walk.walked as f32 / SUBCELLS_PER_CELL as f32;
    if walk.walked == 0 {
        return along;
    }
    let scale = match world.time_mode {
        TimeMode::TurnBased => 1.0,
        TimeMode::RealTime => world.time_scale as f32,
    };
    let second = (carry_ms as f32 * scale / 1_000.0).min(1.0);
    (along + second * SAUNTER_CELLS_PER_MINUTE as f32 / 60.0).min(walk.steps() as f32)
}

/// The NPCs the core puts on the grid of `place` now: not in the party,
/// where their schedules say, and on a cell or a walk.
pub fn people_in_town(world: &VarifWorld, place: PlaceId) -> BTreeSet<PersonId> {
    (0..world.people.len())
        .map(|index| PersonId(index as u32))
        .filter(|id| {
            world
                .person(*id)
                .is_some_and(|person| !person.in_party && person.captive.is_none())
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
                standing_figure(NPC_COLOUR, Stroll::on(&goal), grid, NPC_LIFT),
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
        // Hours may have gone by since the last frame. Someone idling then
        // first walks over to where their saunter begins.
        let goal = match goal {
            Goal::Walking { path, .. }
                if !world.npc_walks.contains_key(&person.0) && !stroll.joins(&path) =>
            {
                Goal::Standing(path[0])
            }
            goal => goal,
        };
        stroll.follow(grid, &goal, step);
        let wanted = figure_transform(&stroll, grid, NPC_LIFT);
        if *transform != wanted {
            *transform = wanted;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::game::travel::HudNote;
    use crate::game::GameCommand;
    use crate::input::PointerGesture;
    use crate::render::view2d::town::view::{
        core, count, figure_cell, run, town_app, window_at_cell, window_at_point,
    };
    use crate::render::view2d::town::FIGURE_SIZE;
    use std::collections::BTreeMap;
    use varif_core::town::{CellPos, TownGrid};
    use varif_core::{Command, SUBCELLS_PER_CELL};

    pub(crate) fn person(world: &VarifWorld, key: &str) -> PersonId {
        let index = world.people.iter().position(|p| p.key == key).unwrap();
        PersonId(index as u32)
    }

    /// The party at Yhlgrym's gate, with the town drawn.
    fn in_yhlgrym() -> App {
        let mut app = town_app();
        into_yhlgrym(&mut app);
        app
    }

    /// Puts the party at Yhlgrym's gate and draws the town. Its members go
    /// with it: who is nearby is read from where the player is.
    pub(crate) fn into_yhlgrym(app: &mut App) {
        let yhlgrym = core(app).find_place("yhlgrym").unwrap();
        let world = &mut app.world_mut().resource_mut::<GameWorld>().0;
        world.party_at = yhlgrym;
        world.party_site = None;
        world.party_pos = None;
        for member in world.people.iter_mut().filter(|p| p.in_party) {
            member.at = yhlgrym;
            member.site = None;
        }
        run(app, 3);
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

    /// Everyone the core puts in the town has a figure where it puts them:
    /// Bren among them, idling by the site his schedule names for the hour.
    #[test]
    fn everyone_the_core_puts_in_the_town_has_a_figure_where_it_puts_them() {
        let mut app = in_yhlgrym();
        let world = core(&app);
        let wanted = on_the_grid(world);
        let bren = person(world, "bren");
        assert!(wanted.contains_key(&bren), "{wanted:?}");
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
        let figures = npc_figures(&mut app);
        assert_eq!(figures, wanted);
        assert!(figures[&bren].distance(cell(site_cell)) < 6.0);
    }

    #[test]
    fn a_figure_walks_to_where_the_schedule_sends_its_person_next() {
        let mut app = in_yhlgrym();
        let bren = person(core(&app), "bren");
        let site = |app: &App| core(app).current_site(bren);
        let from = site(&app);
        let start = npc_figures(&mut app)[&bren];
        let wait = |app: &mut App| {
            app.world_mut()
                .write_message(GameCommand(Command::Wait { hours: 1 }));
            run(app, 1);
        };
        // Turn-based, wait an hour at a time until Bren's span changes, and
        // one more for him to get there.
        for _ in 0..24 {
            wait(&mut app);
            if site(&app) != from {
                break;
            }
        }
        assert_ne!(site(&app), from, "Bren never moved");
        wait(&mut app);
        let to = on_the_grid(core(&app))[&bren];
        let mut last = npc_figures(&mut app)[&bren];
        assert!(last.distance(to) > 2.0, "{last} is there already");
        let mut farthest = 0.0f32;
        for _ in 0..400 {
            run(&mut app, 1);
            let at = npc_figures(&mut app)[&bren];
            farthest = farthest.max(at.distance(last));
            last = at;
            if at == to {
                break;
            }
        }
        assert!(start.distance(to) > 2.0 * farthest, "it jumped {farthest}");
        assert_eq!(last, to);
    }

    pub(crate) fn tap(app: &mut App, at: Vec2) {
        app.world_mut().write_message(PointerGesture::Tap { at });
    }

    /// Taps the middle of `id`'s figure.
    fn tap_person(app: &mut App, id: PersonId) {
        let world = app.world_mut();
        let feet = world
            .query_filtered::<(&PersonRef, &Transform), With<TownNpc>>()
            .iter(world)
            .find(|(person, _)| person.0 == id)
            .map(|(_, transform)| transform.translation.truncate())
            .unwrap();
        let at = window_at_point(app, feet + Vec2::Y * FIGURE_SIZE.y / 2.0);
        tap(app, at);
    }

    fn grid(world: &VarifWorld) -> &TownGrid {
        world.place(world.party_at).unwrap().grid.as_ref().unwrap()
    }

    /// Puts the party on `cell` and lets its figure get there.
    pub(crate) fn put_party(app: &mut App, cell: (u32, u32)) {
        let world = &mut app.world_mut().resource_mut::<GameWorld>().0;
        world.party_pos = Some(CellPos::at_cell(cell));
        world.party_site = None;
        run(app, 30);
    }

    /// The cell `steps` steps short of Bren along the path from the gate.
    pub(crate) fn short_of_bren(app: &App, steps: usize) -> (u32, u32) {
        let world = core(app);
        let bren = world.npc_cell(person(world, "bren")).unwrap();
        let gate = world.party_cell().unwrap_or((10, 0));
        let path = grid(world).path(gate, bren).unwrap();
        path[path.len() - 1 - steps]
    }

    fn apart(a: (u32, u32), b: (u32, u32)) -> u32 {
        a.0.abs_diff(b.0).max(a.1.abs_diff(b.1))
    }

    #[test]
    fn the_cell_beside_someone_is_the_first_next_to_them_on_the_way() {
        let app = in_yhlgrym();
        let world = core(&app);
        let bren = world.npc_cell(person(world, "bren")).unwrap();
        let from = short_of_bren(&app, 4);
        let path = grid(world).path(from, bren).unwrap();
        assert_eq!(
            approach_cell(grid(world), from, bren),
            Some(path[path.len() - 2])
        );
        // Already beside them, the party stays put.
        let beside = path[path.len() - 2];
        assert_eq!(approach_cell(grid(world), beside, bren), Some(beside));
    }

    #[test]
    fn a_tap_on_someone_across_town_walks_over_and_talks_to_them() {
        let mut app = in_yhlgrym();
        let bren = person(core(&app), "bren");
        let start = short_of_bren(&app, 5);
        put_party(&mut app, start);
        tap_person(&mut app, bren);
        for _ in 0..60 {
            run(&mut app, 1);
            if core(&app).conversation.is_some() {
                break;
            }
        }
        let world = core(&app);
        assert_eq!(world.conversation, Some(bren));
        let (party, them) = (world.party_cell().unwrap(), world.npc_cell(bren).unwrap());
        assert_eq!(apart(party, them), 1, "{party:?} beside {them:?}");
        // The figure arrived before the talk began.
        assert_eq!(figure_cell(&mut app), cell(party));
    }

    #[test]
    fn a_tap_on_someone_in_range_talks_to_them_at_once() {
        let mut app = in_yhlgrym();
        let bren = person(core(&app), "bren");
        let beside = short_of_bren(&app, 1);
        put_party(&mut app, beside);
        tap_person(&mut app, bren);
        run(&mut app, 1);
        let world = core(&app);
        assert_eq!(world.conversation, Some(bren));
        assert_eq!(world.party_cell(), Some(beside));
    }

    #[test]
    fn a_tap_on_the_ground_on_the_way_forgets_the_talk() {
        let mut app = in_yhlgrym();
        let bren = person(core(&app), "bren");
        let start = short_of_bren(&app, 5);
        put_party(&mut app, start);
        tap_person(&mut app, bren);
        run(&mut app, 1);
        let h = f32::from(grid(core(&app)).height_at(start.0, start.1).unwrap());
        let at = window_at_cell(&mut app, start, h);
        tap(&mut app, at);
        run(&mut app, 60);
        let world = core(&app);
        assert_eq!(world.conversation, None);
        assert_eq!(world.party_cell(), Some(start));
        assert_eq!(app.world().resource::<PendingTalk>().0, None);
    }

    #[test]
    fn someone_too_hostile_to_talk_says_so_on_the_hud() {
        let mut app = in_yhlgrym();
        let bren = person(core(&app), "bren");
        app.world_mut()
            .write_message(GameCommand(Command::SetAttitude {
                person: bren,
                index: 0,
            }));
        run(&mut app, 1);
        assert!(!core(&app).standing(bren).unwrap().will_talk());
        let beside = short_of_bren(&app, 1);
        put_party(&mut app, beside);
        tap_person(&mut app, bren);
        run(&mut app, 2);
        assert_eq!(core(&app).conversation, None);
        let note = app
            .world()
            .resource::<HudNote>()
            .0
            .clone()
            .unwrap_or_default();
        assert!(note.contains("Bren will not talk"), "{note}");
    }

    /// The draw order of the figure carrying `C`, and of its rim, within
    /// the town's root. No transform propagation runs here.
    fn depths<C: Component>(app: &mut App, keep: impl Fn(&World, Entity) -> bool) -> (f32, f32) {
        let world = app.world_mut();
        let figures: Vec<(Entity, f32, Vec<Entity>)> = world
            .query_filtered::<(Entity, &Transform, &Children), With<C>>()
            .iter(world)
            .map(|(entity, transform, children)| {
                (entity, transform.translation.z, children.to_vec())
            })
            .collect();
        let (_, z, children) = figures
            .into_iter()
            .find(|(entity, ..)| keep(world, *entity))
            .unwrap();
        let rim = world.entity(children[0]).get::<Transform>().unwrap();
        (z, z + rim.translation.z)
    }

    #[test]
    fn the_party_shows_over_someone_on_its_own_cell() {
        let mut app = in_yhlgrym();
        let bren = person(core(&app), "bren");
        let at = core(&app).npc_cell(bren).unwrap();
        put_party(&mut app, at);
        let (party, party_rim) = depths::<TownFigure>(&mut app, |_, _| true);
        let (them, their_rim) = depths::<TownNpc>(&mut app, |world, entity| {
            world.entity(entity).get::<PersonRef>() == Some(&PersonRef(bren))
        });
        assert!(
            their_rim < them && them < party_rim && party_rim < party,
            "rim {their_rim} < Bren {them} < rim {party_rim} < party {party}"
        );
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
