//! The title screen: the act's picture, and over it the name of the game,
//! the Akstada over the newest save, and the saves there are to go back to. A tap anywhere
//! else opens character creation ([`crate::render::creation`]).
//!
//! Each act has a picture ([`PICTURES`]) and a song of its own (`TitleAct2`
//! and the like in `data/render/audio.ron`). [`TitleAct`] says whose is up.

use bevy::camera::visibility::RenderLayers;
use bevy::image::{ImageLoaderSettings, ImageSampler};
use bevy::prelude::*;
use bevy::sprite::Text2dShadow;
use bevy::text::TextBounds;
use bevy::window::PrimaryWindow;
use varif_core::PlayerSetup;

use super::mode::{wanted_mode, Mode};
use super::save::SavePath;
use super::world_res::GameWorld;
use super::GameSet;
use crate::input::PointerGesture;
use crate::render::camera::SCREEN_LAYER;
use crate::render::closing::{save_button, save_note};
use crate::render::hud::{on_panel, BlocksTaps};

/// The widest a line of the title screen may run: a phone held upright
/// shows about 360 logical pixels.
const SCREEN_WIDTH: f32 = 340.0;

/// How far under the middle of the window the saves' buttons start, clear of
/// the Akstada, in logical pixels. PLACEHOLDER.
const SAVES_TOP: f32 = 60.0;

/// The acts' title pictures, the first act's first: the file under `assets/`,
/// and how far across it (0 to 1) a narrow window is centred. An act past the
/// last has the last one's.
const PICTURES: [(&str, f32); 1] = [("title/act_1.jpg", 0.47)];

/// Behind the text and in front of the canvas.
const PICTURE_Z: f32 = -5.0;

/// The picture is dimmed by this so that the text reads over it. PLACEHOLDER.
const PICTURE_TINT: Color = Color::srgb(0.6, 0.6, 0.6);

/// Lifts the words off the picture. PLACEHOLDER.
const SHADOW: Text2dShadow = Text2dShadow {
    offset: Vec2::new(1.5, -1.5),
    color: Color::BLACK,
};

/// The act whose picture and song the title has. The game is all the first
/// act so far, so nothing changes this yet.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TitleAct(pub usize);

impl Default for TitleAct {
    fn default() -> Self {
        TitleAct(1)
    }
}

impl TitleAct {
    fn picture(self) -> (&'static str, f32) {
        PICTURES[self.0.clamp(1, PICTURES.len()) - 1]
    }
}

/// The act's picture, which fills the window, and where across it a narrow
/// window is centred.
#[derive(Component)]
struct TitlePicture(f32);

/// Which screen is up in [`Mode::Title`].
#[derive(SubStates, Default, Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[source(Mode = Mode::Title)]
pub enum TitleScreen {
    /// The name of the game.
    #[default]
    Front,
    /// Choosing who the player is ([`crate::render::creation`]).
    Create,
}

/// The title screen while in [`Mode::Title`], drawn by the screen camera
/// of [`crate::render::camera`].
pub struct TitlePlugin;

impl Plugin for TitlePlugin {
    fn build(&self, app: &mut App) {
        app.add_sub_state::<TitleScreen>()
            .init_resource::<TitleAct>()
            .add_message::<PointerGesture>()
            .add_systems(
                OnEnter(TitleScreen::Front),
                (
                    show_picture.run_if(resource_exists::<AssetServer>),
                    show_title.run_if(resource_exists::<GameWorld>),
                ),
            )
            .add_systems(Update, fill_window.in_set(GameSet::Presentation))
            .add_systems(
                Update,
                leave_title
                    .in_set(GameSet::Input)
                    .after(crate::input::read_pointer)
                    .run_if(resource_exists::<GameWorld>),
            );
    }
}

/// A tap, a click, Enter or Space opens character creation, unless the tap
/// is on a save's button. A world whose
/// journey has started, or with no player to choose, goes straight to the mode
/// the core calls for.
#[allow(clippy::too_many_arguments)]
fn leave_title(
    game: Res<GameWorld>,
    screen: Option<Res<State<TitleScreen>>>,
    mut gestures: MessageReader<PointerGesture>,
    windows: Query<&Window, With<PrimaryWindow>>,
    panels: Query<(&ComputedNode, &UiGlobalTransform, &InheritedVisibility), With<BlocksTaps>>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut next_screen: ResMut<NextState<TitleScreen>>,
    mut next: ResMut<NextState<Mode>>,
) {
    if screen.is_none_or(|screen| *screen.get() != TitleScreen::Front) {
        // A tap on another screen is not one on this.
        gestures.clear();
        return;
    }
    let scale = windows.single().map_or(1.0, Window::scale_factor);
    let tapped = gestures.read().any(
        |gesture| matches!(gesture, PointerGesture::Tap { at } if !on_panel(&panels, *at * scale)),
    );
    let pressed = keys.is_some_and(|keys| keys.any_just_pressed([KeyCode::Enter, KeyCode::Space]));
    if !(tapped || pressed) {
        return;
    }
    if game.0.journey_started || PlayerSetup::of(&game.0).is_none() {
        next.set(wanted_mode(&game.0));
    } else {
        next_screen.set(TitleScreen::Create);
    }
}

fn show_picture(mut commands: Commands, act: Res<TitleAct>, assets: Res<AssetServer>) {
    let (file, focus) = act.picture();
    commands.spawn((
        Sprite {
            image: assets
                .load_builder()
                // Smoothed, since it is a painting and not pixel art.
                .with_settings(|settings: &mut ImageLoaderSettings| {
                    settings.sampler = ImageSampler::linear();
                })
                .load(file),
            color: PICTURE_TINT,
            ..default()
        },
        Transform::from_xyz(0.0, 0.0, PICTURE_Z),
        RenderLayers::layer(SCREEN_LAYER),
        TitlePicture(focus),
        DespawnOnExit(TitleScreen::Front),
    ));
}

/// Keeps the window filled with the picture, cropped rather than stretched.
fn fill_window(
    windows: Query<&Window, With<PrimaryWindow>>,
    images: Option<Res<Assets<Image>>>,
    mut pictures: Query<(&TitlePicture, &mut Sprite, &mut Transform)>,
) {
    let (Ok(window), Some(images)) = (windows.single(), images) else {
        return;
    };
    for (TitlePicture(focus), mut sprite, mut transform) in &mut pictures {
        let Some(image) = images.get(&sprite.image) else {
            continue;
        };
        let image = image.size_f32();
        let size = image * (window.size() / image).max_element();
        let spare = ((size.x - window.width()) / 2.0).max(0.0);
        let x = ((0.5 - focus) * size.x).clamp(-spare, spare);
        if sprite.custom_size != Some(size) || transform.translation.x != x {
            sprite.custom_size = Some(size);
            transform.translation.x = x;
        }
    }
}

fn show_title(mut commands: Commands, game: Res<GameWorld>, path: Option<Res<SavePath>>) {
    let saves = path.as_ref().map(|path| path.kept()).unwrap_or_default();
    // With no save, a new game's first night.
    let sky = path.and_then(|path| path.latest_sky());
    let sky = sky.as_ref().unwrap_or(&game.0.sky);
    let majors: Vec<&str> = sky.majors().iter().map(|a| a.name()).collect();
    let minors: Vec<&str> = sky.minors().iter().map(|m| m.name()).collect();
    info!("Tonight the Akstada are {}.", majors.join(", "));
    info!("Among the lesser stars: {}.", minors.join(", "));

    commands.spawn((
        Text2d::new("Apokruphos"),
        // As wide as [`SCREEN_WIDTH`] lets it be.
        TextFont::from_font_size(56.0),
        TextColor(Color::srgb(0.85, 0.88, 0.95)),
        SHADOW,
        Transform::from_xyz(0.0, 80.0, 0.0),
        RenderLayers::layer(SCREEN_LAYER),
        DespawnOnExit(TitleScreen::Front),
    ));
    commands.spawn((
        Text2d::new(format!("Akstada: {}", majors.join(", "))),
        TextFont::from_font_size(22.0),
        // Wraps to fit a phone held upright.
        TextLayout::justify(Justify::Center),
        TextBounds {
            width: Some(SCREEN_WIDTH),
            height: None,
        },
        TextColor(Color::srgb(0.82, 0.86, 0.96)),
        SHADOW,
        Transform::from_xyz(0.0, 0.0, 0.0),
        RenderLayers::layer(SCREEN_LAYER),
        DespawnOnExit(TitleScreen::Front),
    ));
    commands.spawn((
        Text2d::new(if saves.is_empty() {
            "Tap to begin"
        } else {
            "Tap here for a new game"
        }),
        TextFont::from_font_size(22.0),
        TextColor(Color::srgb(0.93, 0.87, 0.7)),
        SHADOW,
        // Under the saves.
        Transform::from_xyz(0.0, -300.0, 0.0),
        RenderLayers::layer(SCREEN_LAYER),
        DespawnOnExit(TitleScreen::Front),
    ));
    if saves.is_empty() {
        return;
    }
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                top: Val::Percent(50.0),
                width: Val::Percent(100.0),
                margin: UiRect::top(Val::Px(SAVES_TOP)),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(10.0),
                ..default()
            },
            DespawnOnExit(TitleScreen::Front),
            Name::new("Saves"),
        ))
        .with_children(|list| {
            for (label, action) in saves {
                list.spawn((save_button(label, action), BlocksTaps));
            }
            list.spawn(save_note());
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::first_leg;
    use crate::game::{GamePlugin, InsertWorld};

    fn title_app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, GamePlugin, TitlePlugin))
            .insert_world(first_leg());
        app.update();
        app
    }

    #[test]
    fn the_title_is_drawn_by_the_screen_camera_not_into_the_canvas() {
        let mut app = title_app();
        let world = app.world_mut();
        let layers: Vec<Option<RenderLayers>> = world
            .query_filtered::<Option<&RenderLayers>, With<Text2d>>()
            .iter(world)
            .map(|layers| layers.cloned())
            .collect();
        assert_eq!(layers.len(), 3, "the name, the Akstada and the prompt");
        for layers in layers {
            assert_eq!(layers, Some(RenderLayers::layer(SCREEN_LAYER)));
        }
        // The title brings no camera of its own.
        assert_eq!(world.query::<&Camera>().iter(world).count(), 0);
    }

    /// The act's picture covers the window: all its width on a wide one, and
    /// the part round its focus on a narrow one. An act without a picture of
    /// its own has the last there is.
    #[test]
    fn the_picture_fills_the_window() {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            GamePlugin,
            TitlePlugin,
        ))
        .init_asset::<Image>()
        .insert_world(first_leg());
        let window = app
            .world_mut()
            .spawn((Window::default(), PrimaryWindow))
            .id();
        app.update();
        let world = app.world_mut();
        let mut pictures = world.query::<(Entity, &Sprite, &mut TitlePicture)>();
        let (entity, sprite, mut picture) = pictures.single_mut(world).unwrap();
        picture.0 = 0.4;
        let file = sprite.image.id();
        let mut image = Image::default();
        image.resize(bevy::render::render_resource::Extent3d {
            width: 300,
            height: 200,
            ..default()
        });
        let mut images = world.resource_mut::<Assets<Image>>();
        images.insert(file, image).unwrap();
        for (width, height, size, x) in [
            (600, 300, Vec2::new(600.0, 400.0), 0.0),
            (400, 800, Vec2::new(1200.0, 800.0), 120.0),
        ] {
            let mut windows = app.world_mut().get_mut::<Window>(window).unwrap();
            windows.resolution.set(width as f32, height as f32);
            app.update();
            let sprite = app.world().get::<Sprite>(entity).unwrap();
            assert_eq!(sprite.custom_size, Some(size));
            let at = app.world().get::<Transform>(entity).unwrap();
            assert!((at.translation.x - x).abs() < 0.01, "{at:?}");
        }

        assert_eq!(TitleAct::default().picture(), PICTURES[0]);
        assert_eq!(TitleAct(9).picture(), PICTURES[PICTURES.len() - 1]);
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        for (file, _) in PICTURES {
            assert!(assets.join(file).is_file(), "{file}");
        }
    }

    fn mode(app: &App) -> Mode {
        *app.world().resource::<State<Mode>>().get()
    }

    fn screen(app: &App) -> Option<TitleScreen> {
        app.world()
            .get_resource::<State<TitleScreen>>()
            .map(|screen| *screen.get())
    }

    fn tap(app: &mut App) {
        app.world_mut().write_message(PointerGesture::Tap {
            at: Vec2::new(10.0, 10.0),
        });
        for _ in 0..3 {
            app.update();
        }
    }

    /// The title waits for the player; a tap opens character creation, still
    /// in the title's mode.
    #[test]
    fn a_tap_on_the_title_opens_character_creation() {
        let mut app = title_app();
        app.update();
        app.update();
        assert_eq!(screen(&app), Some(TitleScreen::Front));
        tap(&mut app);
        assert_eq!(screen(&app), Some(TitleScreen::Create));
        assert_eq!(mode(&app), Mode::Title);
        let world = app.world_mut();
        assert_eq!(world.query::<&Text2d>().iter(world).count(), 0);
    }

    /// A journey under way has its player already, so the title gives way to
    /// the mode the core calls for.
    #[test]
    fn a_journey_under_way_skips_character_creation() {
        let mut app = title_app();
        app.world_mut()
            .resource_mut::<GameWorld>()
            .0
            .journey_started = true;
        tap(&mut app);
        // The start is Sthepenhall, a place with sites.
        assert_eq!(mode(&app), Mode::Place);
    }

    #[test]
    fn enter_leaves_the_title() {
        let mut app = title_app();
        app.init_resource::<ButtonInput<KeyCode>>();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Enter);
        app.update();
        app.update();
        assert_eq!(screen(&app), Some(TitleScreen::Create));
    }
}
