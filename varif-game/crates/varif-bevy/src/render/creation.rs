//! Character creation: a new game opens on this screen, which chooses who the
//! Pylgrym is before the journey starts ([`Command::ConfigurePlayer`]).
//!
//! Each choice is a row that shows what is chosen. Tapping a row opens its
//! list; the name and the background are typed instead. The pack and the
//! stats are not chosen here: they stay as the world's data gives them.
//!
//! Beside the rows stands the capsule that stands in for the party in the 3D
//! view, drawn by a small camera of its own so that both views have it.
//! PLACEHOLDER: the real person model takes its place ([`spawn_stand_in`]).
//!
//! The screen is part of [`Mode::Title`] ([`TitleScreen::Create`]), so
//! everything that waits for the title to end waits for this too. While it is
//! up it takes the keys, the wheel and the right button from the game, so
//! that typing a name does not move a camera behind it.
//!
//! PLACEHOLDER styling: plain text on a dark page, as the journal has.

use bevy::camera::visibility::RenderLayers;
use bevy::camera::RenderTarget;
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::ecs::system::SystemParam;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::input::touch::Touches;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use varif_core::{
    Akstada, Blood, Command, FactionId, Heritage, PlayerSetup, Tongue, World as VarifWorld,
    MAX_AGE, MIN_AGE,
};

use super::camera::canvas_image;
use super::hud::{BUTTON, INK};
use super::journal::{furthest, DIM, FREE_KEYS, PAGE};
use super::palette::Palette;
use super::view3d::party_model::{BODY_HEIGHT, BODY_RADIUS, FACE_HEIGHT, FACE_SIZE};
use crate::game::commands::apply_commands;
use crate::game::mode::wanted_mode;
use crate::game::title::TitleScreen;
use crate::game::{CommandRefused, CoreEvent, GameCommand, GameSet, GameWorld, Mode};
use crate::input::{PointerGesture, WHEEL_LINE};

/// The most characters a name and a background can have. PLACEHOLDER.
pub const NAME_LENGTH: usize = 40;
pub const BACKGROUND_LENGTH: usize = 240;

/// The widest the screen's content runs, in logical pixels. PLACEHOLDER.
const CONTENT_WIDTH: f32 = 760.0;

/// A chosen entry's colour, and a refusal's. PLACEHOLDER.
const CHOSEN: Color = Color::srgb(0.55, 0.38, 0.16);
const REFUSED: Color = Color::srgb(0.95, 0.5, 0.4);

/// The render layer only the stand-in, its light and its camera are on.
const STAND_IN_LAYER: usize = 7;
/// The stand-in's picture, in art pixels. PLACEHOLDER.
const STAND_IN_SIZE: UVec2 = UVec2::new(96, 160);

/// What is typed rather than picked from a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Words {
    Name,
    Background,
}

/// What is picked from a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Age,
    Blood,
    Heritage,
    Akstada,
    Tongues,
    Primary,
    Secondary,
}

/// Something on the screen that can be pressed, and what it does.
#[derive(Component, Message, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// Type here, or stop typing.
    Type(Words),
    /// Open a list, or close it.
    Open(Field),
    /// Pick the entry at this place in a list ([`entries`]).
    Pick(Field, usize),
    /// Back to the title, forgetting the choices.
    Back,
    /// Set out as chosen.
    Begin,
}

/// The choices so far, and what the screen has open.
#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub setup: PlayerSetup,
    pub typing: Option<Words>,
    pub open: Option<Field>,
    /// Why the world refused the last [`Press::Begin`].
    pub refusal: Option<String>,
}

/// The whole screen.
#[derive(Component)]
pub struct CreationPanel;

/// The scrolled rows.
#[derive(Component)]
pub struct CreationPage;

/// The line that says why the character was refused.
#[derive(Component)]
pub struct RefusalText;

/// One entry of a list, and whether it is chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub chosen: bool,
}

impl Words {
    fn label(self) -> &'static str {
        match self {
            Words::Name => "Name",
            Words::Background => "Background",
        }
    }

    fn length(self) -> usize {
        match self {
            Words::Name => NAME_LENGTH,
            Words::Background => BACKGROUND_LENGTH,
        }
    }

    fn of(self, setup: &PlayerSetup) -> &str {
        match self {
            Words::Name => &setup.name,
            Words::Background => &setup.background,
        }
    }

    fn of_mut(self, setup: &mut PlayerSetup) -> &mut String {
        match self {
            Words::Name => &mut setup.name,
            Words::Background => &mut setup.background,
        }
    }

    /// Adds what was typed, as far as there is room for it.
    fn add(self, setup: &mut PlayerSetup, typed: &str) {
        let words = self.of_mut(setup);
        let room = self.length().saturating_sub(words.chars().count());
        words.extend(typed.chars().filter(|c| !c.is_control()).take(room));
    }
}

impl Field {
    fn label(self) -> &'static str {
        match self {
            Field::Age => "Age",
            Field::Blood => "Blood",
            Field::Heritage => "Heritage",
            Field::Akstada => "Akstada",
            Field::Tongues => "Tongues",
            Field::Primary => "Faction",
            Field::Secondary => "Other factions",
        }
    }

    /// More than one entry can be chosen, or none.
    fn many(self) -> bool {
        matches!(self, Field::Tongues | Field::Secondary)
    }
}

/// The factions in `field`'s list. A faction is offered as a further one only
/// while it is not the first.
fn factions(world: &VarifWorld, setup: &PlayerSetup, field: Field) -> Vec<FactionId> {
    world
        .player_factions()
        .into_iter()
        .map(|faction| faction.id.clone())
        .filter(|id| field == Field::Primary || *id != setup.primary)
        .collect()
}

/// `text` with a capital first letter, as the rules' names are for the middle
/// of a sentence ("the Raven").
fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// What `field`'s list offers, top to bottom.
pub fn entries(world: &VarifWorld, setup: &PlayerSetup, field: Field) -> Vec<Entry> {
    let entry = |name: &str, chosen| Entry {
        name: capital(name),
        chosen,
    };
    match field {
        Field::Age => (MIN_AGE..=MAX_AGE)
            .map(|age| entry(&age.to_string(), age == setup.age))
            .collect(),
        Field::Blood => Blood::ALL
            .map(|blood| entry(blood.name(), blood == setup.blood))
            .into(),
        Field::Heritage => Heritage::ALL
            .map(|people| entry(people.name(), people == setup.heritage))
            .into(),
        Field::Akstada => Akstada::ALL
            .map(|sign| entry(sign.name(), sign == setup.akstada))
            .into(),
        Field::Tongues => Tongue::ALL
            .map(|tongue| entry(tongue.name(), setup.tongues.contains(&tongue)))
            .into(),
        Field::Primary | Field::Secondary => factions(world, setup, field)
            .iter()
            .map(|id| {
                let chosen = match field {
                    Field::Primary => *id == setup.primary,
                    _ => setup.secondary.contains(id),
                };
                entry(&world.faction_name(id), chosen)
            })
            .collect(),
    }
}

/// Adds `item`, or takes it out if it is there.
fn toggle<T: PartialEq>(list: &mut Vec<T>, item: T) {
    if let Some(at) = list.iter().position(|held| *held == item) {
        list.remove(at);
    } else {
        list.push(item);
    }
}

/// Picks the entry at `index` of `field`'s list. An index past its end picks
/// nothing.
fn pick(world: &VarifWorld, setup: &mut PlayerSetup, field: Field, index: usize) {
    if index >= entries(world, setup, field).len() {
        return;
    }
    match field {
        Field::Age => setup.age = MIN_AGE + index as u32,
        Field::Blood => setup.blood = Blood::ALL[index],
        Field::Heritage => setup.heritage = Heritage::ALL[index],
        Field::Akstada => setup.akstada = Akstada::ALL[index],
        Field::Tongues => toggle(&mut setup.tongues, Tongue::ALL[index]),
        Field::Primary => {
            setup.primary = factions(world, setup, field).swap_remove(index);
            setup.secondary.retain(|held| *held != setup.primary);
        }
        Field::Secondary => {
            let faction = factions(world, setup, field).swap_remove(index);
            toggle(&mut setup.secondary, faction);
        }
    }
}

/// What is chosen in `field`, on one line.
fn chosen(world: &VarifWorld, setup: &PlayerSetup, field: Field) -> String {
    let names: Vec<String> = match field {
        // In the order they were picked, which is the order they are kept in.
        Field::Tongues => setup.tongues.iter().map(|t| t.name().into()).collect(),
        Field::Secondary => setup
            .secondary
            .iter()
            .map(|id| world.faction_name(id))
            .collect(),
        _ => entries(world, setup, field)
            .into_iter()
            .filter(|entry| entry.chosen)
            .map(|entry| entry.name)
            .collect(),
    };
    if names.is_empty() {
        "None".to_string()
    } else {
        names.join(", ")
    }
}

/// The creation screen, over the title.
pub struct CreationPlugin;

impl Plugin for CreationPlugin {
    fn build(&self, app: &mut App) {
        let creating = in_state(TitleScreen::Create);
        app.add_message::<Press>()
            .add_message::<PointerGesture>()
            .add_message::<KeyboardInput>()
            .add_systems(
                OnEnter(TitleScreen::Create),
                (start_draft, spawn_screen, spawn_stand_in)
                    .chain()
                    .run_if(resource_exists::<GameWorld>),
            )
            // The systems that read input run on the title too, and drop what
            // they read there: the press that opened this screen is not one on it.
            .init_resource::<Finger>()
            .add_systems(Update, read_keys.before(GameSet::Input))
            .add_systems(
                Update,
                (
                    find_presses.after(crate::input::read_pointer),
                    note_finger,
                    use_presses.run_if(resource_exists::<GameWorld>),
                )
                    .chain()
                    .in_set(GameSet::Input),
            )
            .add_systems(
                Update,
                set_out
                    .in_set(GameSet::Command)
                    .after(apply_commands)
                    .run_if(resource_exists::<GameWorld>)
                    .run_if(creating.clone()),
            )
            .add_systems(
                Update,
                show_draft
                    .in_set(GameSet::Presentation)
                    .run_if(resource_exists::<GameWorld>)
                    .run_if(resource_exists::<Draft>)
                    .run_if(creating),
            );
    }
}

/// Starts from the Pylgrym the world's data has.
fn start_draft(mut commands: Commands, game: Res<GameWorld>) {
    if let Some(setup) = PlayerSetup::of(&game.0) {
        commands.insert_resource(Draft {
            setup,
            typing: None,
            open: None,
            refusal: None,
        });
    }
}

fn button(press: Press, words: &str) -> impl Bundle {
    (
        Node {
            padding: UiRect::axes(Val::Px(18.0), Val::Px(12.0)),
            ..default()
        },
        BackgroundColor(BUTTON),
        press,
        children![(
            Text::new(words),
            TextFont::from_font_size(18.0),
            TextColor(INK),
        )],
    )
}

fn spawn_screen(mut commands: Commands) {
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            right: Val::Px(0.0),
            top: Val::Px(0.0),
            bottom: Val::Px(0.0),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: Val::Px(10.0),
            padding: UiRect::all(Val::Px(12.0)),
            ..default()
        },
        BackgroundColor(PAGE),
        GlobalZIndex(20),
        CreationPanel,
        DespawnOnExit(TitleScreen::Create),
        Name::new("Character creation"),
        children![
            (
                Text::new("Your Pylgrym"),
                TextFont::from_font_size(24.0),
                TextColor(INK),
            ),
            (
                Node {
                    width: Val::Percent(100.0),
                    max_width: Val::Px(CONTENT_WIDTH),
                    // The height left over, however long the rows are.
                    flex_grow: 1.0,
                    flex_basis: Val::Px(0.0),
                    min_height: Val::Px(0.0),
                    column_gap: Val::Px(12.0),
                    ..default()
                },
                StandInPlace,
                children![(
                    Node {
                        flex_grow: 1.0,
                        flex_basis: Val::Px(0.0),
                        min_width: Val::Px(0.0),
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(6.0),
                        overflow: Overflow::scroll_y(),
                        ..default()
                    },
                    ScrollPosition::default(),
                    CreationPage,
                )],
            ),
            (
                Text::new(""),
                TextFont::from_font_size(16.0),
                TextColor(REFUSED),
                RefusalText,
            ),
            (
                Node {
                    width: Val::Percent(100.0),
                    max_width: Val::Px(CONTENT_WIDTH),
                    flex_shrink: 0.0,
                    justify_content: JustifyContent::SpaceBetween,
                    ..default()
                },
                children![button(Press::Back, "Back"), button(Press::Begin, "Set out")],
            ),
        ],
    ));
}

/// The row the rows of choices share with the stand-in's picture.
#[derive(Component)]
struct StandInPlace;

/// Puts the Pylgrym's stand-in beside the choices: the capsule and facing
/// block of the 3D view, in the same colours, drawn into a small picture.
/// Does nothing without a renderer.
fn spawn_stand_in(
    mut commands: Commands,
    place: Query<Entity, With<StandInPlace>>,
    images: Option<ResMut<Assets<Image>>>,
    meshes: Option<ResMut<Assets<Mesh>>>,
    materials: Option<ResMut<Assets<StandardMaterial>>>,
) {
    let (Ok(place), Some(mut images), Some(mut meshes), Some(mut materials)) =
        (place.single(), images, meshes, materials)
    else {
        return;
    };
    let palette = Palette::bundled();
    let mut paint = |name: &str| {
        let [r, g, b] = palette
            .swatches
            .iter()
            .find(|swatch| swatch.name == name)
            .map_or([255; 3], |swatch| swatch.rgb);
        materials.add(StandardMaterial {
            base_color: Color::srgb_u8(r, g, b),
            perceptual_roughness: 1.0,
            reflectance: 0.0,
            ..default()
        })
    };
    let here = || {
        (
            RenderLayers::layer(STAND_IN_LAYER),
            DespawnOnExit(TitleScreen::Create),
        )
    };

    let picture = images.add(canvas_image(STAND_IN_SIZE));
    commands.spawn((
        Mesh3d(meshes.add(Capsule3d::new(BODY_RADIUS, BODY_HEIGHT - 2.0 * BODY_RADIUS))),
        MeshMaterial3d(paint("Cloak Bright")),
        Transform::from_xyz(0.0, BODY_HEIGHT / 2.0, 0.0),
        here(),
    ));
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::from_size(FACE_SIZE))),
        MeshMaterial3d(paint("Skin Light")),
        // On the front, half sunk in, as the party's stand-in has it.
        Transform::from_xyz(0.0, FACE_HEIGHT, -(BODY_RADIUS + FACE_SIZE.z / 2.0 - 0.06)),
        here(),
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: 4_000.0,
            ..default()
        },
        Transform::from_xyz(-2.0, 3.0, -3.0).looking_at(Vec3::ZERO, Vec3::Y),
        here(),
    ));
    commands.spawn((
        Camera3d::default(),
        Camera {
            // Before the world's camera and the screen's.
            order: -3,
            clear_color: ClearColorConfig::Custom(PAGE),
            ..default()
        },
        RenderTarget::from(picture.clone()),
        Msaa::Off,
        Tonemapping::None,
        DebandDither::Disabled,
        Transform::from_xyz(-0.7, 1.4, -2.2)
            .looking_at(Vec3::new(0.0, BODY_HEIGHT / 2.0, 0.0), Vec3::Y),
        here(),
    ));
    commands.entity(place).with_children(|row| {
        row.spawn((
            Node {
                width: Val::Percent(28.0),
                max_width: Val::Px(STAND_IN_SIZE.x as f32 * 2.0),
                aspect_ratio: Some(STAND_IN_SIZE.x as f32 / STAND_IN_SIZE.y as f32),
                align_self: AlignSelf::FlexStart,
                flex_shrink: 0.0,
                ..default()
            },
            ImageNode::new(picture),
            Name::new("Pylgrym stand-in"),
        ));
    });
}

/// The keys, the mouse buttons and the wheel, which character creation
/// takes from the game while it is open.
#[derive(SystemParam)]
struct HeldInput<'w> {
    keys: Option<ResMut<'w, ButtonInput<KeyCode>>>,
    buttons: Option<ResMut<'w, ButtonInput<MouseButton>>>,
    wheel: Option<ResMut<'w, AccumulatedMouseScroll>>,
}

/// Types, scrolls, and reads Enter and Esc; then takes the keys, the wheel
/// and the right button away from the game. Enter and Esc first stop the
/// typing, then set out and go back. A key held down counts once for those.
fn read_keys(
    screen: Option<Res<State<TitleScreen>>>,
    draft: Option<ResMut<Draft>>,
    mut typed: MessageReader<KeyboardInput>,
    held_input: HeldInput,
    mut pages: Pages,
    mut presses: MessageWriter<Press>,
) {
    let HeldInput {
        keys,
        buttons,
        wheel,
    } = held_input;
    let creating = screen.is_some_and(|screen| *screen.get() == TitleScreen::Create);
    let (true, Some(mut draft)) = (creating, draft) else {
        typed.clear();
        return;
    };
    let mut by = 0.0;
    for key in typed.read().filter(|key| key.state.is_pressed()) {
        match (&key.logical_key, draft.typing) {
            (Key::Enter | Key::Escape, Some(_)) if !key.repeat => draft.typing = None,
            (Key::Enter, None) if !key.repeat => {
                presses.write(Press::Begin);
            }
            (Key::Escape, None) if !key.repeat => {
                presses.write(Press::Back);
            }
            (Key::ArrowDown, _) => by += WHEEL_LINE,
            (Key::ArrowUp, _) => by -= WHEEL_LINE,
            (Key::Backspace, Some(words)) => {
                words.of_mut(&mut draft.setup).pop();
            }
            // Backquote opens the dev menu.
            (_, Some(words)) if key.key_code != KeyCode::Backquote => {
                if let Some(text) = &key.text {
                    words.add(&mut draft.setup, text);
                }
            }
            _ => {}
        }
    }

    if let Some(mut keys) = keys {
        let taken: Vec<KeyCode> = keys
            .get_just_pressed()
            .copied()
            .filter(|key| !FREE_KEYS.contains(key))
            .collect();
        for key in taken {
            keys.reset(key);
        }
    }
    if let Some(mut buttons) = buttons {
        buttons.reset(MouseButton::Right);
    }
    if let Some(mut wheel) = wheel {
        by -= match wheel.unit {
            MouseScrollUnit::Line => wheel.delta.y * WHEEL_LINE,
            MouseScrollUnit::Pixel => wheel.delta.y,
        };
        wheel.delta = Vec2::ZERO;
    }
    scroll(&mut pages, by);
}

/// The page, to scroll it.
type Pages<'w, 's> =
    Query<'w, 's, (&'static ComputedNode, &'static mut ScrollPosition), With<CreationPage>>;

/// Moves the page `by` logical pixels further down, as far as it goes.
fn scroll(pages: &mut Pages, by: f32) {
    if by == 0.0 {
        return;
    }
    for (node, mut position) in pages {
        let to = (position.0.y + by).clamp(0.0, furthest(node));
        if position.0.y != to {
            position.0.y = to;
        }
    }
}

type Laid = (
    &'static ComputedNode,
    &'static UiGlobalTransform,
    &'static InheritedVisibility,
);

/// Turns taps into [`Press`]es, and scrolls by a drag. What is scrolled out of
/// the page cannot be tapped.
fn find_presses(
    screen: Option<Res<State<TitleScreen>>>,
    mut gestures: MessageReader<PointerGesture>,
    windows: Query<&Window, With<PrimaryWindow>>,
    targets: Query<(Laid, &Press)>,
    mut pages: ParamSet<(Query<Laid, With<CreationPage>>, Pages)>,
    mut presses: MessageWriter<Press>,
) {
    if screen.is_none_or(|screen| *screen.get() != TitleScreen::Create) {
        gestures.clear();
        return;
    }
    let scale = windows.single().map_or(1.0, Window::scale_factor);
    let on =
        |(node, transform, visible): (&ComputedNode, &UiGlobalTransform, &InheritedVisibility),
         at: Vec2| visible.get() && node.contains_point(*transform, at);
    for gesture in gestures.read() {
        match *gesture {
            PointerGesture::Tap { at } => {
                let at = at * scale;
                let on_page = pages.p0().iter().any(|page| on(page, at));
                let hit = targets.iter().find(|(laid, press)| {
                    (on_page || matches!(press, Press::Back | Press::Begin)) && on(*laid, at)
                });
                if let Some((_, press)) = hit {
                    presses.write(*press);
                }
            }
            PointerGesture::Drag { by } => scroll(&mut pages.p1(), -by.y),
            PointerGesture::Zoom { .. } => {}
        }
    }
}

/// Whether the last press was a finger's rather than the mouse's.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
struct Finger(bool);

/// Notes it when the press begins. A quick tap starts and ends within one
/// frame and is only a tap in the next, when the touch is already forgotten.
fn note_finger(
    touches: Option<Res<Touches>>,
    buttons: Option<Res<ButtonInput<MouseButton>>>,
    mut finger: ResMut<Finger>,
) {
    if touches.is_some_and(|touches| touches.any_just_pressed()) {
        finger.0 = true;
    } else if buttons.is_some_and(|buttons| buttons.just_pressed(MouseButton::Left)) {
        finger.0 = false;
    }
}

/// Does what was pressed.
fn use_presses(
    game: Res<GameWorld>,
    draft: Option<ResMut<Draft>>,
    finger: Res<Finger>,
    mut presses: MessageReader<Press>,
    mut next: ResMut<NextState<TitleScreen>>,
    mut out: MessageWriter<GameCommand>,
) {
    let Some(mut draft) = draft else {
        presses.clear();
        return;
    };
    for press in presses.read() {
        match *press {
            Press::Type(words) => {
                draft.open = None;
                if let Some(answer) = finger.0.then(|| ask(words, &draft.setup)).flatten() {
                    let (typing, setup) = (words, &mut draft.setup);
                    typing.of_mut(setup).clear();
                    typing.add(setup, &answer);
                } else if draft.typing == Some(words) {
                    draft.typing = None;
                } else {
                    draft.typing = Some(words);
                }
            }
            Press::Open(field) => {
                draft.typing = None;
                draft.open = (draft.open != Some(field)).then_some(field);
            }
            Press::Pick(field, index) => {
                draft.typing = None;
                pick(&game.0, &mut draft.setup, field, index);
                if !field.many() {
                    draft.open = None;
                }
            }
            Press::Back => next.set(TitleScreen::Front),
            Press::Begin => {
                draft.typing = None;
                draft.refusal = None;
                out.write(GameCommand(Command::ConfigurePlayer(draft.setup.clone())));
            }
        }
    }
}

/// A phone's browser shows no keyboard for a canvas, so a touch asks for the
/// words in the browser's own box. `None` when it was dismissed, and in every
/// build but the web's.
#[cfg(target_arch = "wasm32")]
fn ask(words: Words, setup: &PlayerSetup) -> Option<String> {
    web_sys::window()?
        .prompt_with_message_and_default(words.label(), words.of(setup))
        .ok()?
}

#[cfg(not(target_arch = "wasm32"))]
fn ask(_words: Words, _setup: &PlayerSetup) -> Option<String> {
    None
}

/// Leaves for the game once the world has taken the character, or says why it
/// did not.
fn set_out(
    game: Res<GameWorld>,
    draft: Option<ResMut<Draft>>,
    mut events: MessageReader<CoreEvent>,
    mut refused: MessageReader<CommandRefused>,
    mut next: ResMut<NextState<Mode>>,
) {
    let taken = events
        .read()
        .any(|CoreEvent(event)| matches!(event, varif_core::Event::PlayerConfigured { .. }));
    if taken {
        next.set(wanted_mode(&game.0));
    }
    if let (Some(CommandRefused(error)), Some(mut draft)) = (refused.read().last(), draft) {
        draft.refusal = Some(format!("{}.", capital(&error.to_string())));
    }
}

/// Writes the rows out again whenever something about them has changed.
fn show_draft(
    mut commands: Commands,
    game: Res<GameWorld>,
    draft: Res<Draft>,
    added: Query<(), Added<CreationPage>>,
    pages: Query<Entity, With<CreationPage>>,
    mut refusals: Query<&mut Text, With<RefusalText>>,
) {
    if !draft.is_changed() && added.is_empty() {
        return;
    }
    for mut text in &mut refusals {
        text.0 = draft.refusal.clone().unwrap_or_default();
    }
    for page in &pages {
        commands
            .entity(page)
            .despawn_related::<Children>()
            .with_children(|page| {
                words_row(page, &draft, Words::Name);
                for field in [
                    Field::Age,
                    Field::Blood,
                    Field::Heritage,
                    Field::Akstada,
                    Field::Tongues,
                ] {
                    field_row(page, &game.0, &draft, field);
                }
                words_row(page, &draft, Words::Background);
                field_row(page, &game.0, &draft, Field::Primary);
                field_row(page, &game.0, &draft, Field::Secondary);
            });
    }
}

/// A row: what it is, and under that what is chosen.
fn row(page: &mut ChildSpawnerCommands, press: Press, label: &str, value: String, lit: bool) {
    page.spawn((
        Node {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            padding: UiRect::axes(Val::Px(12.0), Val::Px(6.0)),
            ..default()
        },
        BackgroundColor(if lit { CHOSEN } else { BUTTON }),
        press,
        children![
            (
                Text::new(label),
                TextFont::from_font_size(13.0),
                TextColor(if lit { INK } else { DIM }),
            ),
            (
                Text::new(value),
                TextFont::from_font_size(17.0),
                TextColor(INK),
            ),
        ],
    ));
}

fn words_row(page: &mut ChildSpawnerCommands, draft: &Draft, words: Words) {
    let typing = draft.typing == Some(words);
    let text = words.of(&draft.setup);
    let shown = match (typing, text.is_empty()) {
        (true, _) => format!("{text}_"),
        (false, true) => "Tap to write".to_string(),
        (false, false) => text.to_string(),
    };
    row(page, Press::Type(words), words.label(), shown, typing);
}

fn field_row(page: &mut ChildSpawnerCommands, world: &VarifWorld, draft: &Draft, field: Field) {
    let open = draft.open == Some(field);
    let value = chosen(world, &draft.setup, field);
    row(page, Press::Open(field), field.label(), value, open);
    if !open {
        return;
    }
    page.spawn(Node {
        flex_wrap: FlexWrap::Wrap,
        flex_shrink: 0.0,
        column_gap: Val::Px(6.0),
        row_gap: Val::Px(6.0),
        padding: UiRect::new(Val::Px(12.0), Val::Px(0.0), Val::Px(2.0), Val::Px(8.0)),
        ..default()
    })
    .with_children(|list| {
        for (index, entry) in entries(world, &draft.setup, field).into_iter().enumerate() {
            list.spawn((
                Node {
                    padding: UiRect::axes(Val::Px(10.0), Val::Px(9.0)),
                    ..default()
                },
                BackgroundColor(if entry.chosen { CHOSEN } else { BUTTON }),
                Press::Pick(field, index),
                children![(
                    Text::new(entry.name),
                    TextFont::from_font_size(16.0),
                    TextColor(INK),
                )],
            ));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{first_leg, messages};
    use crate::{GameLog, InsertWorld, VarifGamePlugins, View};
    use bevy::input::ButtonState;
    use varif_core::CommandError;

    /// The whole game at the title of a phone, without a renderer.
    fn title_app(view: View) -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            VarifGamePlugins { view },
        ))
        .init_resource::<ButtonInput<MouseButton>>()
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<AccumulatedMouseScroll>()
        .add_message::<bevy::input::mouse::MouseWheel>()
        .init_asset::<Image>()
        .init_asset::<Mesh>()
        .init_asset::<StandardMaterial>()
        .insert_world(first_leg());
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        app.update();
        app
    }

    /// Past the title, onto the screen.
    fn creation_app(view: View) -> App {
        let mut app = title_app(view);
        tap(&mut app, Vec2::new(10.0, 10.0));
        assert_eq!(screen(&app), Some(TitleScreen::Create));
        app
    }

    fn tap(app: &mut App, at: Vec2) {
        app.world_mut().write_message(PointerGesture::Tap { at });
        app.update();
        app.update();
    }

    fn screen(app: &App) -> Option<TitleScreen> {
        app.world()
            .get_resource::<State<TitleScreen>>()
            .map(|screen| *screen.get())
    }

    fn mode(app: &App) -> Mode {
        *app.world().resource::<State<Mode>>().get()
    }

    fn draft(app: &App) -> &Draft {
        app.world().resource::<Draft>()
    }

    fn press(app: &mut App, press: Press) {
        app.world_mut().write_message(press);
        app.update();
        app.update();
    }

    /// Picks the entry called `name` from a list.
    fn choose(app: &mut App, field: Field, name: &str) {
        let world = &app.world().resource::<GameWorld>().0;
        let index = entries(world, &draft(app).setup, field)
            .iter()
            .position(|entry| entry.name == name)
            .unwrap_or_else(|| panic!("{field:?} offers no {name}"));
        press(app, Press::Pick(field, index));
    }

    fn key(app: &mut App, key_code: KeyCode, logical_key: Key, repeat: bool) {
        let text = match &logical_key {
            Key::Character(text) => Some(text.clone()),
            Key::Space => Some(" ".into()),
            // What a real keyboard sends with these.
            Key::Enter => Some("\r".into()),
            Key::Escape => Some("\u{1b}".into()),
            _ => None,
        };
        app.world_mut().write_message(KeyboardInput {
            key_code,
            logical_key,
            state: ButtonState::Pressed,
            text,
            repeat,
            window: Entity::PLACEHOLDER,
        });
        app.update();
        app.update();
    }

    fn write(app: &mut App, text: &str) {
        for letter in text.chars() {
            let logical = match letter {
                ' ' => Key::Space,
                letter => Key::Character(letter.to_string().into()),
            };
            key(app, KeyCode::KeyA, logical, false);
        }
    }

    fn clear(app: &mut App) {
        for _ in 0..BACKGROUND_LENGTH {
            app.world_mut().write_message(KeyboardInput {
                key_code: KeyCode::Backspace,
                logical_key: Key::Backspace,
                state: ButtonState::Pressed,
                text: None,
                repeat: true,
                window: Entity::PLACEHOLDER,
            });
        }
        app.update();
    }

    /// A tap so quick that it ends in the frame it began in still counts as a
    /// finger's when it lands, one frame later: a phone asks for the words then.
    #[test]
    fn a_quick_tap_is_a_fingers() {
        use bevy::input::touch::{touch_screen_input_system, TouchInput, TouchPhase};

        let mut app = title_app(View::TwoD);
        app.init_resource::<Touches>()
            .add_message::<TouchInput>()
            .add_systems(PreUpdate, touch_screen_input_system);
        for phase in [TouchPhase::Started, TouchPhase::Ended] {
            app.world_mut().write_message(TouchInput {
                phase,
                position: Vec2::new(10.0, 10.0),
                window: Entity::PLACEHOLDER,
                force: None,
                id: 1,
            });
        }
        app.update();
        app.update();
        assert!(!app.world().resource::<Touches>().any_just_released());
        assert_eq!(*app.world().resource::<Finger>(), Finger(true));

        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Left);
        app.update();
        assert_eq!(*app.world().resource::<Finger>(), Finger(false));
    }

    /// Every word on the page.
    fn page(app: &mut App) -> Vec<String> {
        let world = app.world_mut();
        let mut left = vec![world
            .query_filtered::<Entity, With<CreationPage>>()
            .single(world)
            .unwrap()];
        let mut words = Vec::new();
        while let Some(entity) = left.pop() {
            if let Some(text) = world.get::<Text>(entity) {
                words.push(text.0.clone());
            }
            if let Some(children) = world.get::<Children>(entity) {
                left.extend(children.iter().rev());
            }
        }
        words
    }

    /// A character made on the screen, in either view, is the player the game
    /// starts with, pack and all, and the log rebuilds them.
    #[test]
    fn a_made_character_sets_out() {
        for view in [View::TwoD, View::ThreeD] {
            let mut app = creation_app(view);
            press(&mut app, Press::Type(Words::Name));
            clear(&mut app);
            write(&mut app, "Ysolde Marr");
            press(&mut app, Press::Type(Words::Background));
            clear(&mut app);
            write(&mut app, "Beekeeper");
            choose(&mut app, Field::Age, "31");
            choose(&mut app, Field::Blood, "Blue");
            choose(&mut app, Field::Heritage, "Vhinhili");
            choose(&mut app, Field::Akstada, "The Raven");
            choose(&mut app, Field::Tongues, "Shentz");
            choose(&mut app, Field::Tongues, "Vinhili");
            choose(&mut app, Field::Secondary, "Ecumenci");
            press(&mut app, Press::Begin);
            app.update();
            assert_eq!(mode(&app), Mode::Place);
            assert_eq!(screen(&app), None);

            let game = &app.world().resource::<GameWorld>().0;
            let player = game.player().unwrap();
            assert_eq!(player.name, "Ysolde Marr");
            let sheet = player.sheet.as_ref().unwrap();
            assert_eq!(sheet.background, "Beekeeper");
            assert_eq!((sheet.age, sheet.blood), (31, Blood::Blue));
            assert_eq!(sheet.heritage, Heritage::Vhinhili);
            assert_eq!(sheet.akstada, Akstada::Raven);
            assert_eq!(sheet.tongues, [Tongue::Maphlian, Tongue::Vinhili]);
            assert_eq!(sheet.secondary.len(), 1);
            let pack = |world: &VarifWorld| {
                let sheet = world.player().unwrap().sheet.clone();
                sheet.unwrap().inventory
            };
            assert_eq!(pack(game), pack(&first_leg()));
            let again = app.world().resource::<GameLog>().0.replay().unwrap();
            assert!(again.people == game.people);

            // Nothing of the screen is left behind.
            let world = app.world_mut();
            let left = world
                .query_filtered::<(), Or<(With<CreationPanel>, With<DirectionalLight>)>>()
                .iter(world)
                .count();
            assert_eq!(left, 0);
        }
    }

    /// A refused character stays on the screen, with the reason, until it is
    /// put right.
    #[test]
    fn a_refusal_is_shown_and_can_be_put_right() {
        let mut app = creation_app(View::TwoD);
        let people = app.world().resource::<GameWorld>().0.people.clone();
        press(&mut app, Press::Type(Words::Name));
        clear(&mut app);
        press(&mut app, Press::Begin);
        assert_eq!(mode(&app), Mode::Title);
        let shown = |app: &mut App| {
            let world = app.world_mut();
            let mut texts = world.query_filtered::<&Text, With<RefusalText>>();
            texts.single(world).unwrap().0.clone()
        };
        assert_eq!(shown(&mut app), "The character needs a name.");
        assert!(app.world().resource::<GameWorld>().0.people == people);
        assert!(app.world().resource::<GameLog>().0.entries.is_empty());

        press(&mut app, Press::Type(Words::Name));
        write(&mut app, "Orm");
        press(&mut app, Press::Begin);
        app.update();
        assert_eq!(mode(&app), Mode::Place);
        assert!(!messages::<CommandRefused>(&app)
            .iter()
            .any(|CommandRefused(error)| *error == CommandError::JourneyStarted));
    }

    /// The first faction is never offered as a further one, and only those
    /// open to the player are offered at all.
    #[test]
    fn the_factions_offered_are_the_ones_open_to_the_player() {
        let mut app = creation_app(View::TwoD);
        choose(&mut app, Field::Secondary, "Ecumenci");
        choose(&mut app, Field::Primary, "Ecumenci");
        assert!(draft(&app).setup.secondary.is_empty());
        let game = &app.world().resource::<GameWorld>().0;
        let offered = factions(game, &draft(&app).setup, Field::Secondary);
        assert!(!offered.contains(&draft(&app).setup.primary));
        assert!(!offered.is_empty());
        for id in offered {
            assert!(game.joinable(&id) || id == FactionId::PLAYER);
        }
    }

    /// Enter and Esc stop the typing first, then set out and go back. A key
    /// held since the title does neither.
    #[test]
    fn enter_and_esc() {
        let mut app = title_app(View::TwoD);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Enter);
        key(&mut app, KeyCode::Enter, Key::Enter, false);
        assert_eq!(screen(&app), Some(TitleScreen::Create));
        key(&mut app, KeyCode::Enter, Key::Enter, true);
        assert_eq!(mode(&app), Mode::Title);

        press(&mut app, Press::Type(Words::Name));
        write(&mut app, "x");
        key(&mut app, KeyCode::Escape, Key::Escape, false);
        assert_eq!(draft(&app).typing, None);
        assert_eq!(draft(&app).setup.name, "The Pylgrymx");
        key(&mut app, KeyCode::Escape, Key::Escape, false);
        assert_eq!(screen(&app), Some(TitleScreen::Front));

        // The choices start over.
        tap(&mut app, Vec2::new(10.0, 10.0));
        assert_eq!(draft(&app).setup.name, "The Pylgrym");
        key(&mut app, KeyCode::Enter, Key::Enter, false);
        app.update();
        assert_eq!(mode(&app), Mode::Place);
    }

    /// Typing is held to its length, and what is typed never reaches the game.
    #[test]
    fn typing_has_a_limit_and_stays_on_the_screen() {
        let mut app = creation_app(View::ThreeD);
        press(&mut app, Press::Type(Words::Name));
        write(&mut app, &"v".repeat(NAME_LENGTH));
        assert_eq!(draft(&app).setup.name.chars().count(), NAME_LENGTH);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyV);
        app.update();
        let keys = app.world().resource::<ButtonInput<KeyCode>>();
        assert!(!keys.pressed(KeyCode::KeyV));
    }

    /// One list is open at a time, and shows what it offers. Picking from a
    /// list of one closes it; a list of many stays open.
    #[test]
    fn lists_open_one_at_a_time() {
        let mut app = creation_app(View::TwoD);
        assert!(!page(&mut app).contains(&"The Wraith".to_string()));
        press(&mut app, Press::Open(Field::Akstada));
        assert!(page(&mut app).contains(&"The Wraith".to_string()));
        press(&mut app, Press::Open(Field::Tongues));
        assert!(!page(&mut app).contains(&"The Wraith".to_string()));
        choose(&mut app, Field::Tongues, "Koloudian");
        assert_eq!(draft(&app).open, Some(Field::Tongues));
        assert!(page(&mut app).contains(&"Shentz, Maphlian, Koloudian".to_string()));
        press(&mut app, Press::Open(Field::Blood));
        choose(&mut app, Field::Blood, "Black");
        assert_eq!(draft(&app).open, None);
    }

    /// Lays a node out by hand, as no UI layout runs here.
    fn lay_out(app: &mut App, entity: Entity, centre: Vec2, size: Vec2, content: Vec2) {
        let mut entity = app.world_mut().entity_mut(entity);
        let mut node = entity.get_mut::<ComputedNode>().unwrap();
        node.size = size;
        node.content_size = content;
        node.inverse_scale_factor = 1.0;
        *entity.get_mut::<UiGlobalTransform>().unwrap() =
            UiGlobalTransform::from_translation(centre);
        *entity.get_mut::<InheritedVisibility>().unwrap() = InheritedVisibility::VISIBLE;
    }

    /// A tap presses what it lands on, but not a row scrolled out of the page.
    /// A drag scrolls, no further than the end.
    #[test]
    fn taps_and_drags() {
        let mut app = creation_app(View::TwoD);
        let world = app.world_mut();
        let find = |world: &mut World, wanted: Press| {
            let mut presses = world.query::<(Entity, &Press)>();
            let found = presses.iter(world).find(|(_, press)| **press == wanted);
            found.unwrap().0
        };
        let page = world
            .query_filtered::<Entity, With<CreationPage>>()
            .single(world)
            .unwrap();
        let blood = find(world, Press::Open(Field::Blood));
        let age = find(world, Press::Open(Field::Age));
        let row = Vec2::new(200.0, 40.0);
        let tall = Vec2::new(200.0, 400.0);
        lay_out(
            &mut app,
            page,
            Vec2::new(120.0, 200.0),
            Vec2::new(200.0, 300.0),
            tall,
        );
        lay_out(&mut app, blood, Vec2::new(120.0, 100.0), row, row);
        lay_out(&mut app, age, Vec2::new(120.0, 400.0), row, row);
        tap(&mut app, Vec2::new(120.0, 400.0));
        assert_eq!(draft(&app).open, None);

        app.world_mut().write_message(PointerGesture::Drag {
            by: Vec2::new(0.0, -500.0),
        });
        app.update();
        assert_eq!(app.world().get::<ScrollPosition>(page).unwrap().0.y, 100.0);

        tap(&mut app, Vec2::new(120.0, 100.0));
        assert_eq!(draft(&app).open, Some(Field::Blood));

        let back = find(app.world_mut(), Press::Back);
        lay_out(&mut app, back, Vec2::new(40.0, 600.0), row, row);
        tap(&mut app, Vec2::new(40.0, 600.0));
        assert_eq!(screen(&app), Some(TitleScreen::Front));
        app.update();
        app.update();
        assert_eq!(screen(&app), Some(TitleScreen::Front), "one tap, one press");
    }
}
