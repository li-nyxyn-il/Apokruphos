//! A placeholder compass (playtest of 16 Dec): the top right of the 3D view
//! shows which way the camera faces, as a point of the compass and degrees
//! clockwise from north. PLACEHOLDER until a drawn compass.

use bevy::prelude::*;

use super::talk::Looking;
use crate::game::{GameWorld, Mode};
use crate::render::hud::{INK, PANEL};

/// The node that shows the compass.
#[derive(Component)]
pub struct Compass;

/// What the compass reads for `yaw` degrees clockwise from north, as the
/// nearest of the eight points and the whole degree: "NE 45 deg". The built-in
/// font has no degree sign.
pub fn compass_label(yaw: f32) -> String {
    const POINTS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    let degrees = (yaw.round() as i32).rem_euclid(360);
    let point = POINTS[(((degrees * 2 + 45) / 90) % 8) as usize];
    format!("{point} {degrees} deg")
}

/// Adds the compass to the 3D view.
pub(crate) fn build_compass(app: &mut App) {
    app.add_systems(Startup, spawn_compass).add_systems(
        Update,
        update_compass.before(crate::game::GameSet::Presentation),
    );
}

fn spawn_compass(mut commands: Commands) {
    commands.spawn((
        Text::new(compass_label(0.0)),
        TextFont::from_font_size(16.0),
        TextColor(INK),
        BackgroundColor(PANEL),
        Node {
            position_type: PositionType::Absolute,
            right: Val::Px(8.0),
            top: Val::Px(8.0),
            padding: UiRect::all(Val::Px(6.0)),
            display: Display::None,
            ..default()
        },
        Compass,
        Name::new("Compass"),
    ));
}

/// Shows the camera's heading while exploring the ground; hidden on the
/// title, in the editor, on the strategy map and in a fight.
fn update_compass(
    looking: Option<Looking>,
    mode: Option<Res<State<Mode>>>,
    world: Option<Res<GameWorld>>,
    strategy: Option<Res<super::strategy::StrategyView>>,
    mut compasses: Query<(&mut Text, &mut Node), With<Compass>>,
) {
    let shown = looking.is_some()
        && mode.is_some_and(|mode| !matches!(mode.get(), Mode::Title | Mode::Editor))
        && !strategy.is_some_and(|strategy| strategy.active)
        && !world.is_some_and(|world| world.0.fight.is_some());
    let display = if shown { Display::Flex } else { Display::None };
    let label = looking.map(|looking| compass_label(looking.look().0.yaw));
    for (mut text, mut node) in &mut compasses {
        if node.display != display {
            node.display = display;
        }
        if let Some(label) = &label {
            if text.0 != *label {
                text.0.clone_from(label);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_compass_names_the_nearest_point_and_the_degrees() {
        assert_eq!(compass_label(0.0), "N 0 deg");
        assert_eq!(compass_label(44.6), "NE 45 deg");
        assert_eq!(compass_label(90.0), "E 90 deg");
        assert_eq!(compass_label(202.0), "S 202 deg");
        assert_eq!(compass_label(359.7), "N 0 deg");
        assert_eq!(compass_label(-90.0), "W 270 deg");
    }
}
