//! A frame-rate readout for checking the frame budget on real hardware
//! (Pixel Vista step 57's far vista, min spec GTX 1660). F3 shows or hides
//! it, in either view. It reads Bevy's frame-time diagnostics and draws a
//! line of bevy_ui text at the top right of the screen camera, under the
//! compass.

use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
use bevy::prelude::*;

use crate::render::hud::{INK, PANEL};

/// The key that shows or hides the readout.
pub const FPS_KEY: KeyCode = KeyCode::F3;

/// How many frames the averages and the worst frame look back over: about
/// two seconds at 60 fps.
pub const HISTORY: usize = 120;

/// The readout's text.
#[derive(Component)]
pub struct FpsText;

/// The frame-rate readout, hidden until [`FPS_KEY`] is pressed.
pub struct FpsPlugin;

impl Plugin for FpsPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<FrameTimeDiagnosticsPlugin>() {
            app.add_plugins(FrameTimeDiagnosticsPlugin::new(HISTORY));
        }
        app.add_systems(Startup, spawn_readout)
            .add_systems(Update, (toggle_readout, update_readout).chain());
    }
}

/// The readout's line: smoothed frames per second, the average frame time
/// and the slowest frame in the history, both in milliseconds.
pub fn readout(fps: f64, average_ms: f64, worst_ms: f64) -> String {
    format!("{fps:.0} fps  {average_ms:.1} ms  worst {worst_ms:.1} ms")
}

fn spawn_readout(mut commands: Commands) {
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            // Under the compass and the strategy map's Parchment button,
            // which hold the corner itself.
            top: Val::Px(52.0),
            right: Val::Px(8.0),
            padding: UiRect::axes(Val::Px(6.0), Val::Px(3.0)),
            display: Display::None,
            ..default()
        },
        BackgroundColor(PANEL),
        // Above the HUD, the dialogue panel and the fight screen.
        GlobalZIndex(100),
        Name::new("FPS readout"),
        children![(
            Text::new(""),
            TextFont::from_font_size(14.0),
            TextColor(INK),
            FpsText,
        )],
    ));
}

fn toggle_readout(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    texts: Query<&ChildOf, With<FpsText>>,
    mut nodes: Query<&mut Node>,
) {
    if !keys.is_some_and(|keys| keys.just_pressed(FPS_KEY)) {
        return;
    }
    for parent in &texts {
        if let Ok(mut node) = nodes.get_mut(parent.parent()) {
            node.display = match node.display {
                Display::None => Display::Flex,
                _ => Display::None,
            };
        }
    }
}

fn update_readout(
    diagnostics: Option<Res<DiagnosticsStore>>,
    mut texts: Query<(&mut Text, &ChildOf), With<FpsText>>,
    nodes: Query<&Node>,
) {
    let Some(diagnostics) = diagnostics else {
        return;
    };
    let fps = diagnostics
        .get(&FrameTimeDiagnosticsPlugin::FPS)
        .and_then(|fps| fps.smoothed());
    let frame = diagnostics.get(&FrameTimeDiagnosticsPlugin::FRAME_TIME);
    let average = frame.and_then(|frame| frame.average());
    let worst = frame.and_then(|frame| frame.values().copied().reduce(f64::max));
    let (Some(fps), Some(average), Some(worst)) = (fps, average, worst) else {
        return;
    };
    for (mut text, parent) in &mut texts {
        let shown = nodes
            .get(parent.parent())
            .is_ok_and(|node| node.display != Display::None);
        if shown {
            text.0 = readout(fps, average, worst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_readout_rounds_fps_and_keeps_a_tenth_of_a_millisecond() {
        assert_eq!(
            readout(59.6, 16.78, 22.04),
            "60 fps  16.8 ms  worst 22.0 ms"
        );
    }

    /// F3 shows the readout and F3 again hides it; it starts hidden.
    #[test]
    fn f3_shows_and_hides_the_readout() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, FpsPlugin))
            .init_resource::<ButtonInput<KeyCode>>();
        app.update();
        let shown = |app: &mut App| {
            let world = app.world_mut();
            let parent = world
                .query_filtered::<&ChildOf, With<FpsText>>()
                .single(world)
                .unwrap()
                .parent();
            world.get::<Node>(parent).unwrap().display != Display::None
        };
        assert!(!shown(&mut app));
        let press = |app: &mut App| {
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            keys.press(FPS_KEY);
            app.update();
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            keys.release(FPS_KEY);
            keys.clear();
            app.update();
        };
        press(&mut app);
        assert!(shown(&mut app));
        press(&mut app);
        assert!(!shown(&mut app));
    }
}
