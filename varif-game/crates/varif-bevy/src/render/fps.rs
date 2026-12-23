//! A frame-rate readout for checking the frame budget on real hardware
//! (Pixel Vista step 57's far vista, min spec GTX 1660). F3 shows or hides
//! it, in either view. It reads Bevy's frame-time diagnostics and draws a
//! line of bevy_ui text at the top right of the screen camera, under the
//! compass. In the 3D view it also shows how the scene is lit, since the
//! lights are part of that budget (Lighting System Spec B11).

use bevy::camera::Exposure;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::diagnostic::{DiagnosticsStore, FrameTimeDiagnosticsPlugin};
use bevy::ecs::system::SystemParam;
use bevy::light::{CascadeShadowConfig, DirectionalLightShadowMap};
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;

use crate::render::camera::WorldCamera;
use crate::render::hud::{INK, PANEL};
use crate::render::view3d::lighting::KeyLight;
use crate::render::view3d::local_lights::{shadow_caster, LocalLights, MAX_LOCAL_LIGHTS};
use crate::render::view3d::sky_light::SkyLight;
use crate::settings::{Settings, Shadows};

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

/// How the 3D view is lit this frame, read off the lights and the camera
/// themselves.
#[derive(Clone, Debug, PartialEq)]
pub struct LitScene {
    /// The sun's height, in degrees.
    pub sun_height: f32,
    /// The sun's or the moon's light, in lux.
    pub illuminance: f32,
    pub ambient: f32,
    pub ev100: f32,
    pub bloom: f32,
    pub curve: String,
    /// The sun's or the moon's shadow maps, while it casts any: how many, the
    /// side of each in texels, and how far they reach in metres.
    pub sun_shadows: Option<(usize, usize, f32)>,
    /// How many local lights burn.
    pub local: usize,
    /// The one of them that casts shadows.
    pub caster: Option<String>,
}

/// The readout's lines about the light, short enough to stand beside the HUD
/// in a small window.
pub fn lighting_readout(lit: &LitScene) -> String {
    let shadows = lit
        .sun_shadows
        .map_or("off".to_string(), |(maps, side, reach)| {
            format!("{maps} of {side} px to {reach:.0} m")
        });
    format!(
        "sun {:.1} deg  light {:.0} lux  ambient {:.0}\n\
         EV {:.1}  bloom {:.2}  {}\n\
         shadows {shadows}\n\
         local lights {} of {MAX_LOCAL_LIGHTS}, shadow {}",
        lit.sun_height,
        lit.illuminance,
        lit.ambient,
        lit.ev100,
        lit.bloom,
        lit.curve,
        lit.local,
        lit.caster.as_deref().unwrap_or("off"),
    )
}

/// Where [`LitScene`] is read from; the 2D view has none of it.
#[derive(SystemParam)]
struct SceneLights<'w, 's> {
    key: Query<'w, 's, (&'static DirectionalLight, &'static CascadeShadowConfig), With<KeyLight>>,
    camera: Query<
        'w,
        's,
        (
            &'static AmbientLight,
            &'static Exposure,
            &'static Bloom,
            &'static Tonemapping,
        ),
        With<WorldCamera>,
    >,
    sky: Option<Res<'w, SkyLight>>,
    local: Option<Res<'w, LocalLights>>,
    shadow_map: Option<Res<'w, DirectionalLightShadowMap>>,
    settings: Option<Res<'w, Settings>>,
}

impl SceneLights<'_, '_> {
    fn read(&self) -> Option<LitScene> {
        let (key, cascades) = self.key.single().ok()?;
        let (ambient, exposure, bloom, curve) = self.camera.single().ok()?;
        let local = self.local.as_ref()?;
        let shadow_map = self.shadow_map.as_ref().filter(|_| key.shadow_maps_enabled);
        let fires_cast = self
            .settings
            .as_ref()
            .is_none_or(|settings| settings.graphics().shadows != Shadows::Off);
        Some(LitScene {
            sun_height: self.sky.as_ref()?.sun.elevation_mdeg as f32 / 1000.0,
            illuminance: key.illuminance,
            ambient: ambient.brightness,
            ev100: exposure.ev100,
            bloom: bloom.intensity,
            curve: format!("{curve:?}"),
            sun_shadows: shadow_map.map(|map| {
                let bounds = &cascades.bounds;
                (
                    bounds.len(),
                    map.size,
                    bounds.last().copied().unwrap_or(0.0),
                )
            }),
            local: local.0.len(),
            caster: shadow_caster(&local.0)
                .filter(|_| fires_cast)
                .map(|key| format!("{:?}", key.kind).to_lowercase()),
        })
    }
}

fn spawn_readout(mut commands: Commands) {
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            // Under the compass, the strategy map's Parchment button and the
            // DEV button, which hold the corner itself.
            top: Val::Px(112.0),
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
    lights: SceneLights,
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
            if let Some(lit) = lights.read() {
                text.0 = format!("{}\n{}", text.0, lighting_readout(&lit));
            }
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

    #[test]
    fn the_light_is_told_in_short_lines() {
        let night = LitScene {
            sun_height: -23.44,
            illuminance: 0.0,
            ambient: 600.0,
            ev100: 6.5,
            bloom: 0.15,
            curve: "TonyMcMapface".to_string(),
            sun_shadows: None,
            local: 3,
            caster: Some("campfire".to_string()),
        };
        assert_eq!(
            lighting_readout(&night),
            "sun -23.4 deg  light 0 lux  ambient 600\n\
             EV 6.5  bloom 0.15  TonyMcMapface\n\
             shadows off\nlocal lights 3 of 64, shadow campfire"
        );
        let day = LitScene {
            sun_shadows: Some((3, 2048, 1_000.0)),
            caster: None,
            ..night
        };
        assert!(lighting_readout(&day)
            .ends_with("shadows 3 of 2048 px to 1000 m\nlocal lights 3 of 64, shadow off"));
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
