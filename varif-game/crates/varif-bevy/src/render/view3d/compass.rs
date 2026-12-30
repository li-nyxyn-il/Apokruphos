//! A placeholder compass (playtest of 16 Dec): the top right of the 3D view
//! shows which way the camera faces, as a point of the compass and degrees
//! clockwise from north. Under it is the altitude meter (Casimir, 30 Dec
//! 2026): how high the ground under the party is above the sea, in metres.
//! PLACEHOLDER until a drawn compass and meter.

use bevy::prelude::*;

use super::params::GroundView;
use super::rig::feet_height;
use super::talk::Looking;
use super::terrain::STEP_HEIGHT;
use super::time_lapse::TimeLapse;
use crate::game::level::ActiveBubble;
use crate::game::{GameWorld, Mode};
use crate::render::hud::{INK, PANEL};

/// The node that shows the compass and the altitude.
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

/// What the altitude meter reads for ground `metres` above the sea, to the
/// whole metre: "Altitude 412 m". The sea itself is 0, however deep.
pub fn altitude_label(metres: f32) -> String {
    format!("Altitude {} m", metres.round().max(0.0) as i32)
}

/// The height of the ground under the party, in metres above the sea, or
/// under the view while a journey is watched from above. `None` until the
/// ground is built.
fn altitude(ground: &GroundView) -> Option<f32> {
    let focus = ground.focus.as_deref()?;
    let drawn = ground
        .stream
        .as_deref()
        .and_then(|stream| feet_height(stream, focus));
    // Where no near ground is drawn, such as on a watched journey, the
    // world's own height does.
    drawn.or_else(|| {
        let gen = &ground.ground.as_deref()?.gen;
        let steps = varif_core::ground_height(gen.seed, focus.cell, &gen.maps);
        Some(f32::from(steps) * STEP_HEIGHT)
    })
}

/// Adds the compass and the altitude meter to the 3D view.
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
        TextLayout::justify(Justify::Right),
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

/// Shows the camera's heading and the altitude while exploring the ground;
/// hidden on the title, in the editor, on the strategy map and in a fight.
fn update_compass(
    looking: Option<Looking>,
    ground: GroundView,
    (bubble, lapse): (Option<Res<ActiveBubble>>, Option<Res<TimeLapse>>),
    mode: Option<Res<State<Mode>>>,
    world: Option<Res<GameWorld>>,
    strategy: Option<Res<super::strategy::StrategyView>>,
    mut compasses: Query<(&mut Text, &mut Node), With<Compass>>,
) {
    let shown = looking.is_some()
        && mode.is_some_and(|mode| !matches!(mode.get(), Mode::Title | Mode::Editor))
        && !strategy.is_some_and(|strategy| strategy.open())
        && !world.is_some_and(|world| world.0.fight.is_some());
    let display = if shown { Display::Flex } else { Display::None };
    // At a place with no ground of its own yet the view stays where it last
    // was, and the height there is not the party's.
    let stands_there = bubble.is_none_or(|bubble| bubble.is_dropped_in())
        || lapse.is_some_and(|lapse| lapse.is_aloft());
    let label = looking.map(|looking| {
        let mut label = compass_label(looking.look().0.yaw);
        if let Some(metres) = altitude(&ground).filter(|_| stands_there) {
            label.push('\n');
            label.push_str(&altitude_label(metres));
        }
        label
    });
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

    #[test]
    fn the_altitude_is_in_whole_metres_and_the_sea_is_0() {
        assert_eq!(altitude_label(411.6), "Altitude 412 m");
        assert_eq!(altitude_label(-0.4), "Altitude 0 m");
        assert_eq!(altitude_label(-30.0), "Altitude 0 m");
    }
}
