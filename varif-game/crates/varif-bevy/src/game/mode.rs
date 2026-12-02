//! The view mode, computed from the core so that a load can never leave the
//! view out of step with the world (design, "The view mode is computed from
//! the core").

use bevy::prelude::*;
use varif_core::World as VarifWorld;

use super::world_res::GameWorld;

/// What the game is showing.
#[derive(States, Default, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Mode {
    /// The title screen. The core does not decide when it ends.
    #[default]
    Title,
    /// The strategic map: road travel, and places with no sites.
    Strategic,
    /// The local walkable view of a place with sites.
    Place,
    /// The party's camp.
    Camp,
    /// The editor. The core does not decide this either.
    Editor,
}

/// The dialogue overlay, open over whichever mode is under it while the
/// world holds a conversation.
#[derive(States, Default, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum DialogueOverlay {
    #[default]
    Closed,
    Open,
}

/// The mode the world calls for: camp when camped; the strategic map on
/// the road or in a place with no sites; otherwise the place.
pub fn wanted_mode(world: &VarifWorld) -> Mode {
    if world.camped {
        return Mode::Camp;
    }
    let has_sites = world
        .place(world.party_at)
        .is_some_and(|place| !place.sites.is_empty());
    if world.journey.is_some() || !has_sites {
        Mode::Strategic
    } else {
        Mode::Place
    }
}

/// Sets [`Mode`] and [`DialogueOverlay`] to what the world calls for, except
/// on the title screen and in the editor.
pub fn follow_core_mode(
    game: Option<Res<GameWorld>>,
    mode: Res<State<Mode>>,
    overlay: Res<State<DialogueOverlay>>,
    mut next_mode: ResMut<NextState<Mode>>,
    mut next_overlay: ResMut<NextState<DialogueOverlay>>,
) {
    let Some(game) = game else {
        return;
    };
    if matches!(mode.get(), Mode::Title | Mode::Editor) {
        return;
    }
    let wanted = wanted_mode(&game.0);
    if *mode.get() != wanted {
        next_mode.set(wanted);
    }
    let open = if game.0.conversation.is_some() {
        DialogueOverlay::Open
    } else {
        DialogueOverlay::Closed
    };
    if *overlay.get() != open {
        next_overlay.set(open);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{first_leg, test_app};
    use crate::game::GameCommand;
    use varif_core::{Command, GameMinutes};

    #[test]
    fn the_start_is_a_place_with_sites() {
        assert_eq!(wanted_mode(&first_leg()), Mode::Place);
    }

    #[test]
    fn the_road_is_the_strategic_map_and_a_camp_is_the_camp() {
        let mut world = first_leg();
        let falls = world.find_place("falls").unwrap();
        world
            .apply(Command::Travel {
                to: falls,
                time: GameMinutes::from_hours(1),
            })
            .unwrap();
        assert_eq!(wanted_mode(&world), Mode::Strategic);
        world.apply(Command::MakeCamp).unwrap();
        assert_eq!(wanted_mode(&world), Mode::Camp);
    }

    fn mode(app: &App) -> Mode {
        *app.world().resource::<State<Mode>>().get()
    }

    #[test]
    fn the_title_screen_stays_until_something_leaves_it() {
        let mut app = test_app();
        app.update();
        assert_eq!(mode(&app), Mode::Title);
    }

    #[test]
    fn out_of_the_title_the_mode_follows_the_core() {
        let mut app = test_app();
        app.world_mut()
            .resource_mut::<NextState<Mode>>()
            .set(Mode::Strategic);
        app.update();
        app.update();
        assert_eq!(mode(&app), Mode::Place);

        let falls = app
            .world()
            .resource::<GameWorld>()
            .0
            .find_place("falls")
            .unwrap();
        app.world_mut().write_message(GameCommand(Command::Travel {
            to: falls,
            time: GameMinutes::from_hours(1),
        }));
        app.update();
        app.update();
        assert_eq!(mode(&app), Mode::Strategic);
    }
}
