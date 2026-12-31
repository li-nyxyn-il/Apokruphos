//! The placeholder HUD's buttons and the encounter card (bevy_ui on the
//! screen camera). The design leaves the finished UI for later; these are
//! enough to travel the first leg on screen. Over the buttons stands how the
//! player and the company fare ([`status`]).
//!
//! A button is pressed by a tap from the pointer, hit-tested against the
//! button's laid-out box, so mouse and touch share one path. The map
//! ignores a tap that lands on a panel.

mod status;

use std::borrow::Cow;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use varif_core::combat::CampRite;
use varif_core::{PlaceId, TimeMode, Tongue, TravelMode, World as VarifWorld, HORSE};

use crate::game::auto_walk::AutoWalk;
use crate::game::camp_plan::CampPlan;
use crate::game::marks::{Pin, SelectedPin};
use crate::game::playback::PlaybackQueue;
use crate::game::travel::{
    perform_actions, HudAction, MapOpen, NoRoomAt, OpenPages, SelectedPlace, Sighting, Watching,
};
use crate::game::{GameSet, GameWorld, Mode};
use crate::input::PointerGesture;
use crate::render::palette::LightMode;
use crate::render::view3d::rig::{CameraRig, RigMode};
use crate::render::view3d::sky_light::SkyLight;
use crate::render::view3d::stargaze::Stargaze;
use crate::settings::Settings;

/// A HUD box that a tap on the map should not go through.
#[derive(Component)]
pub struct BlocksTaps;

/// A button and what it does.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HudButton(pub HudAction);

/// The text on a button.
#[derive(Component)]
pub struct ButtonLabel;

/// The line that says something is stalking the party, and in camp who goes
/// without a tent or a seat.
#[derive(Component)]
pub struct StalkerLine;

/// The card shown when something meets the party on the road.
#[derive(Component)]
pub struct EncounterCard;

/// The card's text.
#[derive(Component)]
pub struct CardText;

/// Whether `point` (physical window pixels) falls on any visible panel of
/// `panels`.
pub fn on_panel(
    panels: &Query<(&ComputedNode, &UiGlobalTransform, &InheritedVisibility), With<BlocksTaps>>,
    point: Vec2,
) -> bool {
    panels
        .iter()
        .any(|(node, transform, visible)| visible.get() && node.contains_point(*transform, point))
}

/// Which buttons the HUD shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HudState {
    pub camped: bool,
    /// There was no room for a camp here.
    pub no_room: bool,
    /// The outline of a camp shows on the ground.
    pub outlined: bool,
    pub busy: bool,
    pub card: bool,
    /// Someone in camp could speak a rite over a haunt now.
    pub can_speak_rite: bool,
    /// The party has an evening to spend, in camp or under a roof.
    pub evening: bool,
    /// The party stands in a place the town view draws.
    pub in_town: bool,
    /// The 3D view draws the world, which the settings page is for.
    pub three_d: bool,
    /// The 3D view stands on the ground, with the map put away. Nothing is
    /// planned without looking at it.
    pub no_map: bool,
    /// The player holds the map up, and only what goes with it shows.
    pub map_held: bool,
    /// Something is picked on the map to go to.
    pub goal: bool,
    /// The party stands on the ground and may walk there by itself, and
    /// whether it is doing so.
    pub on_ground: bool,
    pub auto_walks: bool,
    /// It is a point the player has not kept.
    pub pin: bool,
    /// It is a mark.
    pub mark: bool,
    /// The party on the ground has a map to mark what it sees on.
    pub can_sight: bool,
    /// The player looks for a point to mark. Only the button that ends it
    /// shows.
    pub sighting: bool,
    /// The 3D view walks the ground in first person.
    pub first_person: bool,
    /// It is night, and the party on the ground has a Star Chart.
    pub stars: bool,
    /// The view is up at the stars. Only the button down and the one that
    /// lets an hour pass show.
    pub gazing: bool,
    /// The party is at the krypt of a Beyond that has forsaken the player.
    pub penance: bool,
    /// The tongues that can be studied here today, in [`Tongue::ALL`]'s
    /// order.
    pub lessons: [bool; Tongue::ALL.len()],
    /// A conversation, a fight or a page such as the journal is open. The bar
    /// offers nothing meanwhile: what is open has the buttons.
    pub talking: bool,
    /// The party has places in a caravan.
    pub riding: bool,
    /// Somebody follows the player.
    pub company: bool,
    /// The party is in a camp it could leave standing.
    pub can_leave_camp: bool,
    /// The party has left a camp standing.
    pub camp_stands: bool,
    /// The party has captives.
    pub captives: bool,
    /// Someone lies dead here, or the party carries them.
    pub dead: bool,
    /// The other ways of travelling the party owns something for: walking,
    /// riding and driving.
    pub ways: [bool; 3],
}

/// The ways of travelling the bar can offer, as in [`HudState::ways`].
const WAYS: [TravelMode; 3] = TravelMode::ALL;

/// Which ways the bar offers: not the one the party goes by, and none while
/// it rides with a caravan. Owning one horse is enough for the button, which
/// then says how many are missing.
fn ways(world: &varif_core::World) -> [bool; 3] {
    WAYS.map(|mode| {
        world.ride.is_none()
            && mode != world.travel_mode
            && match mode {
                TravelMode::OnFoot => true,
                TravelMode::Horse => world.party_animals(HORSE).next().is_some(),
                TravelMode::Caravan => world.wagons_at_hand() > 0,
            }
    })
}

/// Whether `action`'s button shows in `state`.
pub fn shows(action: HudAction, state: HudState) -> bool {
    if state.talking {
        return false;
    }
    let idle = !state.busy;
    if state.gazing {
        return idle && matches!(action, HudAction::Stargaze | HudAction::PassHour);
    }
    if state.sighting && idle {
        return action == HudAction::Sight;
    }
    if state.map_held {
        let goes_with_it = matches!(
            action,
            HudAction::ToggleMap
                | HudAction::Travel
                | HudAction::Watch
                | HudAction::AutoWalk
                | HudAction::KeepMark
                | HudAction::RubOut
                | HudAction::Go(_)
                | HudAction::LeaveCaravan
                | HudAction::Camp
        );
        if !goes_with_it && idle {
            return false;
        }
    }
    match action {
        HudAction::MakeCamp => idle && !state.camped,
        HudAction::Travel => {
            idle && !state.no_map && (!state.camped || state.can_leave_camp) && !state.outlined
        }
        HudAction::Watch => {
            idle && state.three_d
                && state.goal
                && (!state.camped || state.can_leave_camp)
                && !state.outlined
        }
        HudAction::AutoWalk => {
            idle && state.on_ground
                && (state.auto_walks || state.goal && !state.camped && !state.outlined)
        }
        HudAction::SlowerWalk | HudAction::FasterWalk => idle && state.auto_walks,
        HudAction::KeepMark => idle && !state.no_map && state.pin,
        HudAction::RubOut => idle && !state.no_map && state.mark,
        HudAction::Sight => idle && state.can_sight && !state.outlined,
        HudAction::Camp => idle && (state.can_leave_camp || state.camp_stands),
        HudAction::NoCamp => idle && state.outlined,
        HudAction::RoughHalt => idle && !state.camped && state.no_room && !state.outlined,
        HudAction::Go(mode) => {
            let way = WAYS.iter().position(|way| *way == mode);
            idle && !state.camped && way.is_some_and(|way| state.ways[way])
        }
        HudAction::LeaveCaravan => idle && state.riding,
        HudAction::Rest | HudAction::PackUp => idle && state.camped,
        HudAction::Penance => idle && state.penance,
        HudAction::Study(tongue) => {
            let at = Tongue::ALL.iter().position(|other| *other == tongue);
            idle && at.is_some_and(|at| state.lessons[at])
        }
        HudAction::ToggleClock | HudAction::Journal | HudAction::Pylgrym | HudAction::Pack => idle,
        HudAction::Company => idle && state.company,
        HudAction::Captives => idle && state.captives,
        HudAction::Dead => idle && state.dead,
        HudAction::Evening => idle && state.evening,
        HudAction::SpeakRite => idle && state.camped && state.can_speak_rite,
        HudAction::Skip => state.busy && !state.card,
        HudAction::Continue => state.card,
        HudAction::ToggleMap => idle && state.in_town,
        HudAction::NarrowView | HudAction::WidenView => idle && state.first_person,
        HudAction::Stargaze => idle && state.stars,
        HudAction::Settings => idle && state.three_d,
        // Made on pages of their own.
        HudAction::Choose(_)
        | HudAction::Audio(_)
        | HudAction::FightsLive(_)
        | HudAction::OnPage(_)
        | HudAction::ToCamp
        | HudAction::PackFirst
        | HudAction::LeaveStanding
        // Only while looking at the stars.
        | HudAction::PassHour => false,
    }
}

/// The words on a button. `map_open` is the map looked at from a town.
pub fn label(action: HudAction, time_mode: TimeMode, map_open: bool) -> Cow<'static, str> {
    let words = match action {
        HudAction::Study(tongue) => return format!("Study {}", tongue.name()).into(),
        HudAction::ToggleMap if map_open => "Town",
        HudAction::ToggleMap => "Map",
        HudAction::Travel => "Travel",
        // With the map put away it is the only way to set out.
        HudAction::Watch if map_open => "Watch the way",
        HudAction::Watch => "Travel",
        HudAction::AutoWalk => "Auto-walk",
        HudAction::SlowerWalk => "Slower",
        HudAction::FasterWalk => "Faster",
        HudAction::KeepMark => "Mark it",
        HudAction::RubOut => "Rub it out",
        HudAction::Sight => "Mark a place",
        HudAction::MakeCamp => "Make camp",
        HudAction::NoCamp => "Not here",
        HudAction::RoughHalt => "Rough halt",
        HudAction::Rest => "Rest",
        HudAction::PackUp => "Pack up",
        HudAction::Evening => "Evening",
        HudAction::SpeakRite => "Speak the rite",
        HudAction::Go(TravelMode::OnFoot) => "Walk",
        HudAction::Go(TravelMode::Horse) => "Ride",
        HudAction::Go(TravelMode::Caravan) => "Drive wagon",
        HudAction::LeaveCaravan => "Leave caravan",
        HudAction::Penance => "Do penance",
        HudAction::ToggleClock => match time_mode {
            TimeMode::TurnBased => "Clock: turns",
            TimeMode::RealTime => "Clock: real time",
        },
        HudAction::Journal => "Journal",
        HudAction::Pack => "Pack",
        HudAction::Company => "Company",
        HudAction::Camp => "Your camp",
        HudAction::Captives => "Captives",
        HudAction::Dead => "The dead",
        HudAction::Skip => "Skip",
        HudAction::Continue => "Continue",
        HudAction::NarrowView => "Narrower view",
        HudAction::WidenView => "Wider view",
        HudAction::Stargaze => "Stargaze",
        HudAction::PassHour => "Let an hour pass",
        HudAction::Pylgrym => "Pylgrym",
        HudAction::Settings => "Settings",
        // Worded on the pages that have them.
        HudAction::ToCamp | HudAction::PackFirst | HudAction::LeaveStanding => "",
        HudAction::Choose(_)
        | HudAction::Audio(_)
        | HudAction::FightsLive(_)
        | HudAction::OnPage(_) => "",
    };
    words.into()
}

/// The buttons along the bottom and those for studying after them.
fn bar_buttons() -> impl Iterator<Item = HudAction> {
    BAR.into_iter()
        .chain(Tongue::ALL.into_iter().map(HudAction::Study))
}

/// The buttons along the bottom, in order.
const BAR: [HudAction; 35] = [
    HudAction::ToggleMap,
    HudAction::Travel,
    HudAction::Watch,
    HudAction::AutoWalk,
    HudAction::SlowerWalk,
    HudAction::FasterWalk,
    HudAction::KeepMark,
    HudAction::RubOut,
    HudAction::Sight,
    HudAction::MakeCamp,
    HudAction::NoCamp,
    HudAction::RoughHalt,
    HudAction::Rest,
    HudAction::PackUp,
    HudAction::Camp,
    HudAction::Evening,
    HudAction::SpeakRite,
    HudAction::Go(TravelMode::OnFoot),
    HudAction::Go(TravelMode::Horse),
    HudAction::Go(TravelMode::Caravan),
    HudAction::LeaveCaravan,
    HudAction::Penance,
    HudAction::Skip,
    HudAction::Journal,
    HudAction::Pylgrym,
    HudAction::Pack,
    HudAction::Company,
    HudAction::Captives,
    HudAction::Dead,
    HudAction::ToggleClock,
    HudAction::NarrowView,
    HudAction::WidenView,
    HudAction::Stargaze,
    HudAction::PassHour,
    HudAction::Settings,
];

pub(crate) const PANEL: Color = Color::srgba(0.02, 0.02, 0.06, 0.8);
pub(crate) const BUTTON: Color = Color::srgb(0.28, 0.2, 0.12);
pub(crate) const INK: Color = Color::srgb(0.93, 0.9, 0.82);

/// The HUD's buttons and card.
pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PointerGesture>()
            .add_message::<HudAction>()
            .add_systems(
                OnExit(Mode::Title),
                spawn_hud.run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                press_buttons
                    .in_set(GameSet::Input)
                    .after(crate::input::read_pointer)
                    .before(perform_actions),
            )
            .add_systems(
                Update,
                (show_buttons, show_stalker, status::show_status)
                    .in_set(GameSet::Presentation)
                    .after(crate::game::playback::play)
                    .run_if(resource_exists::<GameWorld>),
            );
    }
}

fn button(action: HudAction) -> impl Bundle {
    (
        Node {
            padding: UiRect::axes(Val::Px(12.0), Val::Px(10.0)),
            ..default()
        },
        BackgroundColor(BUTTON),
        HudButton(action),
        BlocksTaps,
        children![(
            Text::new(label(action, TimeMode::TurnBased, false)),
            TextFont::from_font_size(16.0),
            TextColor(INK),
            ButtonLabel,
        )],
    )
}

fn spawn_hud(mut commands: Commands) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(8.0),
                right: Val::Px(8.0),
                bottom: Val::Px(8.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                ..default()
            },
            DespawnOnEnter(Mode::Title),
            Name::new("HUD foot"),
        ))
        .with_children(|foot| {
            status::spawn_status(foot);
            foot.spawn((
                Node {
                    flex_wrap: FlexWrap::Wrap,
                    column_gap: Val::Px(6.0),
                    row_gap: Val::Px(6.0),
                    ..default()
                },
                Name::new("HUD buttons"),
            ))
            .with_children(|bar| {
                for action in bar_buttons() {
                    bar.spawn(button(action));
                }
            });
        });

    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Percent(10.0),
            right: Val::Percent(10.0),
            top: Val::Percent(20.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        StalkerLine,
        children![(
            Text::new(""),
            TextFont::from_font_size(18.0),
            TextColor(INK),
            BackgroundColor(PANEL),
        )],
    ));

    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Percent(10.0),
            right: Val::Percent(10.0),
            top: Val::Percent(35.0),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: Val::Px(12.0),
            padding: UiRect::all(Val::Px(14.0)),
            display: Display::None,
            ..default()
        },
        BackgroundColor(PANEL),
        DespawnOnEnter(Mode::Title),
        EncounterCard,
        BlocksTaps,
        children![
            (
                Text::new(""),
                TextFont::from_font_size(18.0),
                TextColor(INK),
                TextLayout::justify(Justify::Center),
                CardText,
            ),
            button(HudAction::Continue),
        ],
    ));
}

/// What the player has noticed stalking the party, in words.
fn stalker_words(bubble: &varif_core::Bubble, world: &varif_core::World) -> Option<String> {
    let mob = &bubble.stalker(world)?.def;
    Some(format!(
        "Something is stalking you: {}.",
        mob.name().to_lowercase()
    ))
}

/// Says when the player has noticed a creature that stalks them.
fn show_stalker(
    game: Res<GameWorld>,
    bubble: Option<Res<crate::game::level::ActiveBubble>>,
    mut lines: Query<(&mut Node, &Children), With<StalkerLine>>,
    mut texts: Query<&mut Text>,
) {
    let world = &game.0;
    let quiet = world.fight.is_some() || world.conversation.is_some();
    let stalker = bubble
        .as_ref()
        .and_then(|bubble| bubble.0.as_ref())
        .and_then(|bubble| stalker_words(bubble, world));
    let stores = world.camped.then(|| world.stores().lacks().join("\n"));
    let stores = stores.filter(|lacks| !lacks.is_empty());
    let words = match (stalker, stores) {
        _ if quiet => None,
        (Some(stalker), Some(stores)) => Some(format!("{stalker}\n{stores}")),
        (stalker, stores) => stalker.or(stores),
    };
    for (mut node, children) in &mut lines {
        let display = if words.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
        let Some(words) = &words else { continue };
        for child in children.iter() {
            if let Ok(mut text) = texts.get_mut(child) {
                if text.0 != *words {
                    text.0.clone_from(words);
                }
            }
        }
    }
}

/// A tap on a shown button presses it.
fn press_buttons(
    mut gestures: MessageReader<PointerGesture>,
    windows: Query<&Window, With<PrimaryWindow>>,
    buttons: Query<(
        &HudButton,
        &ComputedNode,
        &UiGlobalTransform,
        &InheritedVisibility,
    )>,
    mut actions: MessageWriter<HudAction>,
) {
    let Ok(window) = windows.single() else {
        gestures.clear();
        return;
    };
    for gesture in gestures.read() {
        let PointerGesture::Tap { at } = gesture else {
            continue;
        };
        let point = *at * window.scale_factor();
        let pressed = buttons.iter().find(|(_, node, transform, visible)| {
            visible.get() && node.contains_point(**transform, point)
        });
        if let Some((button, ..)) = pressed {
            actions.write(button.0);
        }
    }
}

/// Where the game stands, which decides the buttons the HUD shows.
#[derive(SystemParam)]
struct ButtonsState<'w> {
    game: Res<'w, GameWorld>,
    queue: Option<Res<'w, PlaybackQueue>>,
    mode: Res<'w, State<Mode>>,
    map_open: Option<Res<'w, MapOpen>>,
    pages: OpenPages<'w>,
    view: Option<Res<'w, crate::View>>,
    rig: Option<Res<'w, CameraRig>>,
    sky: Option<Res<'w, SkyLight>>,
    gaze: Option<Res<'w, Stargaze>>,
    settings: Option<Res<'w, Settings>>,
    bubble: Option<Res<'w, crate::game::level::ActiveBubble>>,
    ground: Option<Res<'w, crate::game::level::WorldGround>>,
    no_room: Option<Res<'w, NoRoomAt>>,
    selected: Option<Res<'w, SelectedPlace>>,
    pin: Option<Res<'w, SelectedPin>>,
    sighting: Option<Res<'w, Sighting>>,
    watching: Option<Res<'w, Watching>>,
    auto: Option<Res<'w, AutoWalk>>,
    camp: Option<Res<'w, CampPlan>>,
}

/// The HUD's buttons and labels, and the encounter card.
#[derive(SystemParam)]
struct HudNodes<'w, 's> {
    added: Query<'w, 's, (), Added<HudButton>>,
    buttons: Query<
        'w,
        's,
        (&'static HudButton, &'static mut Node, &'static Children),
        Without<EncounterCard>,
    >,
    labels: Query<'w, 's, &'static mut Text, (With<ButtonLabel>, Without<CardText>)>,
    cards: Query<'w, 's, &'static mut Node, (With<EncounterCard>, Without<HudButton>)>,
    card_text: Query<'w, 's, &'static mut Text, (With<CardText>, Without<ButtonLabel>)>,
}

/// Shows the buttons that apply now, the clock's mode and the card.
fn show_buttons(
    buttons_state: ButtonsState,
    hud_nodes: HudNodes,
    mut was: Local<(bool, bool, bool, bool)>,
) {
    let HudNodes {
        added,
        mut buttons,
        mut labels,
        mut cards,
        mut card_text,
    } = hud_nodes;
    let ButtonsState {
        game,
        queue,
        mode,
        map_open,
        pages,
        view,
        rig,
        sky,
        gaze,
        settings,
        bubble,
        ground,
        no_room,
        selected,
        pin,
        sighting,
        watching,
        auto,
        camp,
    } = buttons_state;
    let is_3d = view.as_deref() == Some(&crate::View::ThreeD);
    let dropped_in = bubble.as_deref().is_some_and(|b| b.is_dropped_in());
    let first_person =
        is_3d && dropped_in && rig.is_some_and(|rig| rig.mode == RigMode::FirstPerson);
    let gazing = gaze.is_some_and(|gaze| gaze.is_open());
    let night = sky.is_some_and(|sky| sky.mode == LightMode::Night);
    let auto_walks = auto.is_some_and(|auto| auto.is_on());
    let now = (first_person, night, gazing, auto_walks);
    let changed = now != *was
        || settings.as_ref().is_some_and(|set| set.is_changed())
        || game.is_changed()
        || mode.is_changed()
        || queue.as_ref().is_some_and(|queue| queue.is_changed())
        || map_open.as_ref().is_some_and(|open| open.is_changed())
        || pages.changed()
        || bubble.as_ref().is_some_and(|bubble| bubble.is_changed())
        || ground.as_ref().is_some_and(|ground| ground.is_changed())
        || no_room.as_ref().is_some_and(|at| at.is_changed())
        || camp.as_ref().is_some_and(|camp| camp.is_changed())
        || selected.as_ref().is_some_and(|picked| picked.is_changed())
        || pin.as_ref().is_some_and(|pin| pin.is_changed())
        || watching
            .as_ref()
            .is_some_and(|watching| watching.is_changed())
        || sighting
            .as_ref()
            .is_some_and(|sighting| sighting.is_changed())
        || !added.is_empty();
    if !changed {
        return;
    }
    *was = now;
    let world = &game.0;
    let can_switch_3d = dropped_in
        || ground
            .as_deref()
            .is_some_and(|g| crate::game::level::can_drop_in(world, &g.gen));
    // The card would lie across the fight it opened, with its Continue hidden.
    let card = queue.as_ref().and_then(|queue| queue.0.card());
    let card = card.filter(|_| world.fight.is_none());
    let rite = world.camp_rites().into_iter().next();
    let outlined = camp.is_some_and(|camp| camp.is_showing());
    let map_up = map_open.is_some_and(|open| open.0);
    let pin = pin.as_ref().and_then(|pin| pin.0.as_ref());
    let bound = (selected.and_then(|picked| picked.0))
        .is_some_and(|to| world.away() || to != world.party_at);
    let no_map = is_3d && dropped_in && !map_up;
    // A way watched in the world is over once the party stands on the ground.
    let landing = is_3d
        && !dropped_in
        && watching.is_some_and(|watching| watching.wanted && watching.under_way);
    let state = HudState {
        goal: bound || pin.is_some(),
        on_ground: is_3d && dropped_in,
        auto_walks,
        pin: matches!(pin, Some(Pin::Point { .. })),
        mark: matches!(pin, Some(Pin::Mark(_))),
        can_sight: no_map && world.carries_map(),
        sighting: sighting.is_some_and(|sighting| sighting.0),
        camped: world.camped,
        no_room: no_room.as_ref().is_some_and(|at| at.here(world)),
        outlined,
        can_speak_rite: rite.is_some(),
        evening: world.has_evening(),
        busy: queue.as_ref().is_some_and(|queue| queue.0.busy()) || landing,
        card: card.is_some(),
        in_town: if is_3d {
            can_switch_3d
        } else {
            *mode.get() == Mode::Place && super::view2d::town::in_a_town(world)
        },
        three_d: is_3d,
        no_map,
        map_held: is_3d && dropped_in && map_up,
        first_person,
        stars: is_3d && dropped_in && night && world.carries_star_chart(),
        gazing,
        penance: world.penance_here().is_some(),
        lessons: {
            let lessons = world.lessons();
            Tongue::ALL.map(|tongue| lessons.iter().any(|lesson| lesson.tongue == tongue))
        },
        // A fight takes only its own orders, like a conversation.
        talking: world.conversation.is_some() || world.fight.is_some() || pages.any(),
        riding: world.ride.is_some(),
        company: world.company().people > 1,
        can_leave_camp: crate::game::camp_trip::can_leave(world),
        camp_stands: world.standing_camp.is_some(),
        captives: !world.captives().is_empty(),
        dead: !world.dead_here().is_empty(),
        ways: ways(world),
    };
    for (button, mut node, children) in &mut buttons {
        let display = if shows(button.0, state) {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
        for child in children.iter() {
            if let Ok(mut text) = labels.get_mut(child) {
                let words = if is_3d && button.0 == HudAction::ToggleMap {
                    if state.map_held {
                        "Put away map".into()
                    } else if dropped_in {
                        "Map".into()
                    } else if world.camped {
                        "Camp".into()
                    } else {
                        "Drop in".into()
                    }
                } else if button.0 == HudAction::Camp && world.standing_camp.is_none() {
                    "Leave camp".into()
                } else if gazing && button.0 == HudAction::Stargaze {
                    "Look down".into()
                } else if auto_walks && button.0 == HudAction::AutoWalk {
                    "Stop walking".into()
                } else if outlined && button.0 == HudAction::MakeCamp {
                    "Pitch here".into()
                } else {
                    label(button.0, world.time_mode, map_up)
                };
                // The wider button says how wide the view is now. In words:
                // Bevy's built-in font has no degree sign.
                // The rite's button says who speaks, over what, and the odds.
                let words = match (&settings, button.0) {
                    (_, HudAction::SpeakRite) => match &rite {
                        Some(rite) => rite_words(world, rite),
                        None => words.to_string(),
                    },
                    (Some(settings), HudAction::WidenView) => {
                        format!("{words} ({} deg)", settings.first_person_fov())
                    }
                    // And the faster one how fast the party goes.
                    (Some(settings), HudAction::FasterWalk) => {
                        format!("{words} ({}x)", settings.walk_pace())
                    }
                    _ => words.into_owned(),
                };
                if text.0 != words {
                    text.0 = words;
                }
            }
        }
    }
    for mut node in &mut cards {
        let display = if card.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    if let Some((from, to)) = card {
        let words = card_words(world, from, to);
        for mut text in &mut card_text {
            if text.0 != words {
                text.0 = words.clone();
            }
        }
    }
}

/// What the button for a rite in camp says.
fn rite_words(world: &VarifWorld, rite: &CampRite) -> String {
    let speaker = world.person(rite.speaker).map_or("?", |p| p.name.as_str());
    format!("{speaker}: cast out the {}. {}", rite.mob.name(), rite.odds)
}

/// What the encounter card says: the road's two ends, or the town alone when
/// they are the same place.
fn card_words(world: &VarifWorld, from: PlaceId, to: PlaceId) -> String {
    let name = |place| world.place(place).map_or("?", |place| place.name.as_str());
    if from == to {
        return format!("Something meets the party in {}.", name(from));
    }
    format!(
        "Something meets the party on the road from {} to {}.",
        name(from),
        name(to)
    )
}

#[cfg(test)]
mod tests;
