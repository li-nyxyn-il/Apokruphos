//! A display check on the title screen, for trying the game on a new
//! device such as a phone browser (roadmap step 14).
//!
//! A second camera renders a test card into an image the size of Iyve's
//! pixel canvas (option A, 480 × 270), and the title screen shows that
//! image. If the card shows, render-to-texture works on the device. A line
//! under it reports the largest texture the GPU allows.

use bevy::camera::visibility::RenderLayers;
use bevy::camera::{ClearColorConfig, RenderTarget};
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::render::renderer::RenderDevice;

use super::mode::Mode;
use crate::render::camera::{CANVAS_SIZE, SCREEN_LAYER};

/// The size of the test card: the pixel canvas of option A.
pub const CARD_SIZE: UVec2 = CANVAS_SIZE;

/// How big the card is shown on the title screen.
const SHOWN_SIZE: Vec2 = Vec2::new(320.0, 180.0);

/// The render layer only the card's camera sees: not the world's, which
/// goes into the pixel canvas, nor the screen's.
const CARD_LAYER: usize = 2;

/// The display check, while the title screen shows.
pub struct ProbePlugin;

impl Plugin for ProbePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(Mode::Title), show_card)
            .add_systems(Update, report_texture_limit.run_if(in_state(Mode::Title)));
    }
}

/// The line that reports the largest texture.
#[derive(Component)]
pub struct LimitLine;

/// Bars of colour across the card, so a broken image is easy to tell from a
/// working one.
const BARS: [(f32, f32, f32); 6] = [
    (0.85, 0.25, 0.25),
    (0.9, 0.6, 0.2),
    (0.9, 0.85, 0.3),
    (0.3, 0.75, 0.35),
    (0.25, 0.5, 0.9),
    (0.6, 0.35, 0.85),
];

fn show_card(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let card = images.add(Image::new_target_texture(
        CARD_SIZE.x,
        CARD_SIZE.y,
        TextureFormat::Rgba8UnormSrgb,
        None,
    ));
    let layer = || RenderLayers::layer(CARD_LAYER);
    let screen = || RenderLayers::layer(SCREEN_LAYER);
    let scoped = || DespawnOnExit(Mode::Title);

    commands.spawn((
        Camera2d,
        Camera {
            order: -1,
            clear_color: ClearColorConfig::Custom(Color::srgb(0.08, 0.1, 0.2)),
            ..default()
        },
        RenderTarget::from(card.clone()),
        layer(),
        scoped(),
    ));
    let width = CARD_SIZE.x as f32 / BARS.len() as f32;
    for (index, (red, green, blue)) in BARS.into_iter().enumerate() {
        let x = -(CARD_SIZE.x as f32) / 2.0 + width * (index as f32 + 0.5);
        commands.spawn((
            Sprite::from_color(Color::srgb(red, green, blue), Vec2::new(width, 130.0)),
            Transform::from_xyz(x, 40.0, 0.0),
            layer(),
            scoped(),
        ));
    }
    commands.spawn((
        Text2d::new("render to texture"),
        TextFont::from_font_size(36.0),
        TextColor(Color::WHITE),
        Transform::from_xyz(0.0, -75.0, 1.0),
        layer(),
        scoped(),
    ));

    commands.spawn((
        Sprite {
            image: card,
            custom_size: Some(SHOWN_SIZE),
            ..default()
        },
        Transform::from_xyz(0.0, -150.0, 0.0),
        screen(),
        scoped(),
    ));
    commands.spawn((
        Text2d::new("Largest texture: waiting for the GPU"),
        TextFont::from_font_size(18.0),
        TextColor(Color::srgb(0.65, 0.7, 0.85)),
        Transform::from_xyz(0.0, -260.0, 0.0),
        LimitLine,
        screen(),
        scoped(),
    ));
}

/// Fills in the limit once the render device exists. On the web it is made
/// after the first frames.
fn report_texture_limit(
    device: Option<Res<RenderDevice>>,
    mut lines: Query<&mut Text2d, With<LimitLine>>,
) {
    let Some(device) = device else {
        return;
    };
    let text = format!(
        "Largest texture: {} px",
        device.limits().max_texture_dimension_2d
    );
    for mut line in &mut lines {
        if line.0 != text {
            line.0 = text.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::first_leg;
    use crate::game::{GamePlugin, InsertWorld};
    use crate::render::camera::WORLD_LAYER;

    #[test]
    fn the_title_screen_renders_a_card_of_the_canvas_size_into_an_image_it_shows() {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            GamePlugin,
            ProbePlugin,
        ))
        .init_asset::<Image>()
        .insert_world(first_leg());
        app.update();

        let world = app.world_mut();
        let targets: Vec<Handle<Image>> = world
            .query::<&RenderTarget>()
            .iter(world)
            .filter_map(|target| match target {
                RenderTarget::Image(image) => Some(image.handle.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(targets.len(), 1, "one camera renders into an image");
        let card = &targets[0];
        let size = world.resource::<Assets<Image>>().get(card).unwrap().size();
        assert_eq!(size, CARD_SIZE);
        let shown: Vec<Option<RenderLayers>> = world
            .query::<(&Sprite, Option<&RenderLayers>)>()
            .iter(world)
            .filter(|(sprite, _)| &sprite.image == card)
            .map(|(_, layers)| layers.cloned())
            .collect();
        assert_eq!(
            shown,
            vec![Some(RenderLayers::layer(SCREEN_LAYER))],
            "the title screen shows the card"
        );
        let lines: Vec<Option<RenderLayers>> = world
            .query_filtered::<Option<&RenderLayers>, With<LimitLine>>()
            .iter(world)
            .map(|layers| layers.cloned())
            .collect();
        assert_eq!(lines, vec![Some(RenderLayers::layer(SCREEN_LAYER))]);
    }

    #[test]
    fn the_card_is_drawn_on_a_layer_of_its_own() {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            GamePlugin,
            ProbePlugin,
        ))
        .init_asset::<Image>()
        .insert_world(first_leg());
        app.update();

        let world = app.world_mut();
        let card_camera = world
            .query_filtered::<&RenderLayers, With<RenderTarget>>()
            .single(world)
            .unwrap()
            .clone();
        assert_eq!(card_camera, RenderLayers::layer(CARD_LAYER));
        assert!(!card_camera.intersects(&RenderLayers::layer(WORLD_LAYER)));
        assert!(!card_camera.intersects(&RenderLayers::layer(SCREEN_LAYER)));
    }
}
