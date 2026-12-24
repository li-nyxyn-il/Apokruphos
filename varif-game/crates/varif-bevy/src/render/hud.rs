//! The placeholder HUD's buttons and the encounter card (bevy_ui on the
//! screen camera). The design leaves the finished UI for later; these are
//! enough to travel the first leg on screen.
//!
//! A button is pressed by a tap from the pointer, hit-tested against the
//! button's laid-out box, so mouse and touch share one path. The map
//! ignores a tap that lands on a panel.

use std::borrow::Cow;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use varif_core::combat::CampRite;
use varif_core::{PlaceId, TimeMode, Tongue, TravelMode, World as VarifWorld, HORSE};

use crate::game::camp_plan::CampPlan;
use crate::game::playback::PlaybackQueue;
use crate::game::travel::{perform_actions, HudAction, MapOpen, NoRoomAt, OpenPages};
use crate::game::{GameSet, GameWorld, Mode};
use crate::input::PointerGesture;
use crate::render::view3d::rig::{CameraRig, RigMode};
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

/// The line that says something is stalking the party, and in camp how long
/// its stores last.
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
    /// A night watch would do some good: there is wood for a fire, and no
    /// leaguestone.
    pub can_watch: bool,
    /// The party stands in a place the town view draws.
    pub in_town: bool,
    /// The 3D view draws the world, which the settings page is for.
    pub three_d: bool,
    /// The 3D view walks the ground in first person.
    pub first_person: bool,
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
    match action {
        HudAction::MakeCamp => idle && !state.camped,
        HudAction::Travel => idle && (!state.camped || state.can_leave_camp) && !state.outlined,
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
        HudAction::Watch => idle && state.camped && state.can_watch,
        HudAction::SpeakRite => idle && state.camped && state.can_speak_rite,
        HudAction::Skip => state.busy && !state.card,
        HudAction::Continue => state.card,
        HudAction::ToggleMap => idle && state.in_town,
        HudAction::NarrowView | HudAction::WidenView => idle && state.first_person,
        HudAction::Settings => idle && state.three_d,
        // Made on pages of their own.
        HudAction::Choose(_)
        | HudAction::OnPage(_)
        | HudAction::ToCamp
        | HudAction::PackFirst
        | HudAction::LeaveStanding => false,
    }
}

/// The words on a button. `map_open` is the map looked at from a town.
pub fn label(action: HudAction, time_mode: TimeMode, map_open: bool) -> Cow<'static, str> {
    let words = match action {
        HudAction::Study(tongue) => return format!("Study {}", tongue.name()).into(),
        HudAction::ToggleMap if map_open => "Town",
        HudAction::ToggleMap => "Map",
        HudAction::Travel => "Travel",
        HudAction::MakeCamp => "Make camp",
        HudAction::NoCamp => "Not here",
        HudAction::RoughHalt => "Rough halt",
        HudAction::Rest => "Rest",
        HudAction::PackUp => "Pack up",
        HudAction::Watch => "Night watch",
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
        HudAction::Pylgrym => "Pylgrym",
        HudAction::Settings => "Settings",
        // Worded on the pages that have them.
        HudAction::ToCamp | HudAction::PackFirst | HudAction::LeaveStanding => "",
        HudAction::Choose(_) | HudAction::OnPage(_) => "",
    };
    words.into()
}

/// The buttons along the bottom and those for studying after them.
fn bar_buttons() -> impl Iterator<Item = HudAction> {
    BAR.into_iter()
        .chain(Tongue::ALL.into_iter().map(HudAction::Study))
}

/// The buttons along the bottom, in order.
const BAR: [HudAction; 26] = [
    HudAction::ToggleMap,
    HudAction::Travel,
    HudAction::MakeCamp,
    HudAction::NoCamp,
    HudAction::RoughHalt,
    HudAction::Rest,
    HudAction::PackUp,
    HudAction::Camp,
    HudAction::Watch,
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
                (show_buttons, show_stalker)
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
                flex_wrap: FlexWrap::Wrap,
                column_gap: Val::Px(6.0),
                row_gap: Val::Px(6.0),
                ..default()
            },
            DespawnOnEnter(Mode::Title),
            Name::new("HUD buttons"),
        ))
        .with_children(|bar| {
            for action in bar_buttons() {
                bar.spawn(button(action));
            }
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
    let stores = world.camped.then(|| world.stores().lines().join("\n"));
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
    settings: Option<Res<'w, Settings>>,
    bubble: Option<Res<'w, crate::game::level::ActiveBubble>>,
    ground: Option<Res<'w, crate::game::level::WorldGround>>,
    no_room: Option<Res<'w, NoRoomAt>>,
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
    mut was_first_person: Local<bool>,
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
        settings,
        bubble,
        ground,
        no_room,
        camp,
    } = buttons_state;
    let is_3d = view.as_deref() == Some(&crate::View::ThreeD);
    let dropped_in = bubble.as_deref().is_some_and(|b| b.is_dropped_in());
    let first_person =
        is_3d && dropped_in && rig.is_some_and(|rig| rig.mode == RigMode::FirstPerson);
    let changed = first_person != *was_first_person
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
        || !added.is_empty();
    if !changed {
        return;
    }
    *was_first_person = first_person;
    let world = &game.0;
    let can_switch_3d = dropped_in
        || ground
            .as_deref()
            .is_some_and(|g| crate::game::level::can_drop_in(world, &g.gen));
    let card = queue.as_ref().and_then(|queue| queue.0.card());
    let rite = world.camp_rites().into_iter().next();
    let outlined = camp.is_some_and(|camp| camp.is_showing());
    let state = HudState {
        camped: world.camped,
        no_room: no_room.as_ref().is_some_and(|at| at.here(world)),
        outlined,
        can_speak_rite: rite.is_some(),
        can_watch: world.can_burn_a_fire() && !world.at_leaguestone(),
        busy: queue.as_ref().is_some_and(|queue| queue.0.busy()),
        card: card.is_some(),
        in_town: if is_3d {
            can_switch_3d
        } else {
            *mode.get() == Mode::Place && super::view2d::town::in_a_town(world)
        },
        three_d: is_3d,
        first_person,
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
    let map_open = map_open.is_some_and(|open| open.0);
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
                    if dropped_in {
                        "Map".into()
                    } else if world.camped {
                        "Camp".into()
                    } else {
                        "Drop in".into()
                    }
                } else if button.0 == HudAction::Camp && world.standing_camp.is_none() {
                    "Leave camp".into()
                } else if outlined && button.0 == HudAction::MakeCamp {
                    "Pitch here".into()
                } else {
                    label(button.0, world.time_mode, map_open)
                };
                // The wider button says how wide the view is now. In words:
                // Bevy's built-in font has no degree sign.
                // The rite's button says who speaks, over what, and the odds.
                let words = match (&settings, button.0) {
                    (_, HudAction::Watch) => {
                        let watcher = world.watching().and_then(|id| world.person(id));
                        let who = watcher.map_or("nobody", |p| p.name.as_str());
                        format!("{words}: {who}")
                    }
                    (_, HudAction::SpeakRite) => match &rite {
                        Some(rite) => rite_words(world, rite),
                        None => words.to_string(),
                    },
                    (Some(settings), HudAction::WidenView) => {
                        format!("{words} ({} deg)", settings.first_person_fov())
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
mod tests {
    use super::*;
    use crate::game::playback::{Beat, PlaybackPlugin};
    use crate::game::testing::first_leg;
    use crate::game::travel::TravelPlugin;
    use crate::game::{GamePlugin, InsertWorld};
    use bevy::window::WindowResolution;
    use varif_core::DebugCommand;

    const IDLE: HudState = HudState {
        camped: false,
        no_room: false,
        outlined: false,
        can_speak_rite: false,
        can_watch: false,
        busy: false,
        card: false,
        in_town: false,
        three_d: false,
        first_person: false,
        penance: false,
        lessons: [false; Tongue::ALL.len()],
        talking: false,
        riding: false,
        company: false,
        can_leave_camp: false,
        camp_stands: false,
        captives: false,
        dead: false,
        ways: [false; 3],
    };

    /// The buttons shown follow the state: idle, camped, busy, a card, in a
    /// town, and talking.
    #[test]
    fn the_buttons_follow_the_state() {
        let shown = |state| -> Vec<HudAction> {
            bar_buttons()
                .chain([HudAction::Continue])
                .filter(|action| shows(*action, state))
                .collect()
        };
        assert_eq!(
            shown(IDLE),
            vec![
                HudAction::Travel,
                HudAction::MakeCamp,
                HudAction::Journal,
                HudAction::Pylgrym,
                HudAction::Pack,
                HudAction::ToggleClock
            ]
        );
        let stuck = HudState {
            no_room: true,
            ..IDLE
        };
        assert!(shown(stuck).contains(&HudAction::RoughHalt));
        let camped = HudState {
            camped: true,
            ..IDLE
        };
        assert_eq!(
            shown(camped),
            vec![
                HudAction::Rest,
                HudAction::PackUp,
                HudAction::Journal,
                HudAction::Pylgrym,
                HudAction::Pack,
                HudAction::ToggleClock
            ]
        );
        // Each tongue taught here has a button of its own.
        let mut lessons = IDLE.lessons;
        lessons[Tongue::ALL
            .iter()
            .position(|t| *t == Tongue::Aphlian)
            .unwrap()] = true;
        assert!(shown(HudState { lessons, ..camped }).contains(&HudAction::Study(Tongue::Aphlian)));
        assert_eq!(
            shown(HudState { lessons, ..camped }).len(),
            shown(camped).len() + 1
        );
        let haunted = HudState {
            can_speak_rite: true,
            ..camped
        };
        assert!(shown(haunted).contains(&HudAction::SpeakRite));
        let with_wood = HudState {
            can_watch: true,
            ..camped
        };
        assert!(shown(with_wood).contains(&HudAction::Watch));
        let packed = HudState {
            camped: false,
            can_watch: true,
            ..haunted
        };
        assert!(!shown(packed).contains(&HudAction::Watch));
        assert!(!shown(packed).contains(&HudAction::SpeakRite));
        let riding = HudState {
            riding: true,
            ..IDLE
        };
        assert!(shown(riding).contains(&HudAction::LeaveCaravan));
        let busy = HudState { busy: true, ..IDLE };
        assert_eq!(shown(busy), vec![HudAction::Skip]);
        let card = HudState {
            busy: true,
            card: true,
            ..IDLE
        };
        assert_eq!(shown(card), vec![HudAction::Continue]);

        // In a town the Map button shows, first on the bar, unless busy.
        let town = HudState {
            in_town: true,
            ..IDLE
        };
        assert!(shows(HudAction::ToggleMap, town));
        assert!(!shows(HudAction::ToggleMap, IDLE));
        assert!(!shows(
            HudAction::ToggleMap,
            HudState { busy: true, ..town }
        ));
        assert_eq!(BAR[0], HudAction::ToggleMap);
        // The first-person view's width is set only while it shows.
        let first_person = HudState {
            first_person: true,
            ..IDLE
        };
        for action in [HudAction::NarrowView, HudAction::WidenView] {
            assert!(shows(action, first_person));
            assert!(!shows(action, IDLE));
            assert!(!shows(
                action,
                HudState {
                    busy: true,
                    ..first_person
                }
            ));
        }
        // The settings are the 3D view's.
        let in_3d = HudState {
            three_d: true,
            ..IDLE
        };
        assert!(shows(HudAction::Settings, in_3d) && !shows(HudAction::Settings, IDLE));
        // While talking the bar offers nothing.
        let talking = HudState {
            talking: true,
            three_d: true,
            first_person: true,
            ..town
        };
        assert!(BAR.into_iter().all(|action| !shows(action, talking)));

        // The Map button says where it goes.
        assert_eq!(
            label(HudAction::ToggleMap, TimeMode::TurnBased, false),
            "Map"
        );
        assert_eq!(
            label(HudAction::ToggleMap, TimeMode::TurnBased, true),
            "Town"
        );
    }

    fn hud_app() -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            GamePlugin,
            PlaybackPlugin,
            TravelPlugin,
            HudPlugin,
        ))
        .insert_world(first_leg());
        app.world_mut().spawn((
            Window {
                resolution: WindowResolution::new(800, 600),
                ..default()
            },
            PrimaryWindow,
        ));
        app.update();
        app.world_mut()
            .resource_mut::<NextState<Mode>>()
            .set(Mode::Strategic);
        app.update();
        app.update();
        app
    }

    fn displayed(app: &mut App) -> Vec<HudAction> {
        let world = app.world_mut();
        world
            .query::<(&HudButton, &Node)>()
            .iter(world)
            .filter(|(_, node)| node.display != Display::None)
            .map(|(button, _)| button.0)
            .collect()
    }

    #[test]
    fn leaving_the_title_shows_the_idle_buttons() {
        let mut app = hud_app();
        let mut shown = displayed(&mut app);
        shown.sort_by_key(|action| BAR.iter().position(|bar| bar == action));
        // The party starts in Sthepenhall, a town: the Map button shows,
        // and Donold follows.
        assert_eq!(
            shown,
            vec![
                HudAction::ToggleMap,
                HudAction::Travel,
                HudAction::MakeCamp,
                HudAction::Journal,
                HudAction::Pylgrym,
                HudAction::Pack,
                HudAction::Company,
                HudAction::ToggleClock
            ]
        );
    }

    #[test]
    fn an_encounter_shows_the_card_with_its_road() {
        let mut app = hud_app();
        let world = &app.world().resource::<GameWorld>().0;
        let (from, to) = (world.party_at, world.find_place("falls").unwrap());
        app.world_mut()
            .resource_mut::<PlaybackQueue>()
            .0
            .push([Beat::Encounter { from, to }]);
        app.update();
        assert_eq!(displayed(&mut app), vec![HudAction::Continue]);
        let world = app.world_mut();
        let card = world
            .query_filtered::<&Node, With<EncounterCard>>()
            .single(world)
            .unwrap();
        assert_eq!(card.display, Display::Flex);
        let text = world
            .query_filtered::<&Text, With<CardText>>()
            .single(world)
            .unwrap();
        assert!(
            text.0.contains("Sthepenhall") && text.0.contains("Falls"),
            "{}",
            text.0
        );
    }

    /// In camp, the watch goes round the party and then to nobody, and the
    /// button says who has it.
    #[test]
    fn the_night_watch_button_passes_the_watch_round_the_party() {
        let mut app = hud_app();
        app.world_mut().resource_mut::<GameWorld>().0.camped = true;
        app.update();
        let party = app.world().resource::<GameWorld>().0.party_ids();
        let turns = party.into_iter().map(Some).chain([None]);
        for watcher in turns {
            app.world_mut().write_message(HudAction::Watch);
            app.update();
            app.update();
            let world = &app.world().resource::<GameWorld>().0;
            assert_eq!(world.watcher, watcher);
            let who = watcher.map_or("nobody".to_string(), |id| {
                world.person(id).unwrap().name.clone()
            });
            let world = app.world_mut();
            let label = world
                .query::<(&HudButton, &Children)>()
                .iter(world)
                .find(|(button, _)| button.0 == HudAction::Watch)
                .map(|(_, children)| children[0])
                .unwrap();
            let words = &world.get::<Text>(label).unwrap().0;
            assert!(words.contains(&format!("Night watch: {who}")), "{words}");
        }
    }

    /// In camp, a line says how long the stores last. On the road there is
    /// none.
    #[test]
    fn a_camp_says_how_long_its_stores_last() {
        let mut app = hud_app();
        let line = |app: &mut App| {
            let world = app.world_mut();
            let (node, children) = world
                .query_filtered::<(&Node, &Children), With<StalkerLine>>()
                .single(world)
                .unwrap();
            let text = world.get::<Text>(children[0]).unwrap().0.clone();
            (node.display != Display::None).then_some(text)
        };
        app.update();
        assert_eq!(line(&mut app), None);
        let world = &mut app.world_mut().resource_mut::<GameWorld>().0;
        let days = DebugCommand::Provision { days: 4 };
        world.apply(varif_core::Command::Debug(days)).unwrap();
        world.camped = true;
        app.update();
        let words = "Food for 4 days. Water for 4 days. Wood for 4 nights.";
        assert_eq!(line(&mut app).as_deref(), Some(words));
    }

    /// In camp, the rite's button gives the speaker, the spirit and the odds,
    /// and pressing it speaks the rite.
    #[test]
    fn a_haunted_party_in_camp_can_speak_the_rite() {
        use varif_core::combat::{Haunt, HauntSource, HauntState};
        let mut app = hud_app();
        let world = &mut app.world_mut().resource_mut::<GameWorld>().0;
        let player = world.player_id().unwrap();
        world.people[player.index()]
            .sheet
            .as_mut()
            .unwrap()
            .learn_litany();
        world.camped = true;
        world.haunts.push(Haunt {
            spirit: 7,
            mob: varif_core::MobId::new("mahni"),
            source: HauntSource::WraithDefeat,
            state: HauntState::Dormant,
            mountain_nights: 0,
            started_on: world.date,
            rite_night: None,
        });
        let odds = world.camp_rites()[0].odds.to_string();
        app.update();
        assert!(displayed(&mut app).contains(&HudAction::SpeakRite));
        let world = app.world_mut();
        let label = world
            .query::<(&HudButton, &Children)>()
            .iter(world)
            .find(|(button, _)| button.0 == HudAction::SpeakRite)
            .map(|(_, children)| children[0])
            .unwrap();
        let words = world.get::<Text>(label).unwrap().0.clone();
        assert!(words.contains("The Pylgrym: cast out the Mahni"), "{words}");
        assert!(words.contains(&odds), "{words}");

        app.world_mut().write_message(HudAction::SpeakRite);
        app.update();
        app.update();
        assert!(!displayed(&mut app).contains(&HudAction::SpeakRite));
        let note = app
            .world()
            .resource::<crate::game::travel::HudNote>()
            .0
            .clone();
        assert!(note.is_some_and(|note| note.contains("the rite")));
    }

    /// The bar offers a way of travelling once the party owns a part of what
    /// it takes, and never the one it goes by.
    #[test]
    fn the_bar_offers_the_ways_the_party_owns_something_for() {
        use varif_core::{Animal, AnimalCondition, MobId, Wagon};
        let mut world = first_leg();
        assert_eq!(ways(&world), [false; 3]);
        let mob = MobId::new(HORSE);
        world.animals.push(Animal {
            name: "Ash".into(),
            condition: AnimalCondition::fresh(varif_core::mob(&mob).unwrap()),
            mob,
            owner: world.player_id().unwrap(),
        });
        assert_eq!(ways(&world), [false, true, false]);
        world.wagons.push(Wagon {
            stands: Some(world.party_spot()),
            ..Wagon::default()
        });
        assert_eq!(ways(&world), [false, true, true]);
        world.travel_mode = TravelMode::Horse;
        let state = HudState {
            ways: ways(&world),
            ..IDLE
        };
        assert!(shows(HudAction::Go(TravelMode::OnFoot), state));
        assert!(shows(HudAction::Go(TravelMode::Caravan), state));
        assert!(!shows(HudAction::Go(TravelMode::Horse), state));
    }

    /// An encounter forced in a town has the town at both ends of its road.
    #[test]
    fn an_encounter_in_a_town_names_the_town_once() {
        let world = first_leg();
        let (town, falls) = (world.party_at, world.find_place("falls").unwrap());
        assert_eq!(
            card_words(&world, town, town),
            "Something meets the party in Sthepenhall."
        );
        assert_eq!(
            card_words(&world, town, falls),
            "Something meets the party on the road from Sthepenhall to Hylvynhani Falls."
        );
    }

    #[test]
    fn a_tap_on_a_button_presses_it() {
        let mut app = hud_app();
        // Lay the Make camp button out by hand: no UI layout runs here.
        let world = app.world_mut();
        let button = world
            .query::<(Entity, &HudButton)>()
            .iter(world)
            .find(|(_, button)| button.0 == HudAction::MakeCamp)
            .map(|(entity, _)| entity)
            .unwrap();
        let mut entity = world.entity_mut(button);
        entity.get_mut::<ComputedNode>().unwrap().size = Vec2::new(100.0, 40.0);
        *entity.get_mut::<UiGlobalTransform>().unwrap() =
            UiGlobalTransform::from_translation(Vec2::new(200.0, 500.0));
        *entity.get_mut::<InheritedVisibility>().unwrap() = InheritedVisibility::VISIBLE;

        world.write_message(PointerGesture::Tap {
            at: Vec2::new(230.0, 510.0),
        });
        app.update();
        // The core refuses a camp inside a town: the press reached it.
        let note = app
            .world()
            .resource::<crate::game::travel::HudNote>()
            .0
            .clone();
        assert!(note.is_some_and(|note| note.contains("camp")));
    }

    #[test]
    fn a_hidden_panel_does_not_block_taps() {
        let mut world = World::new();
        let node = ComputedNode {
            size: Vec2::new(200.0, 100.0),
            ..default()
        };
        let transform = UiGlobalTransform::from(bevy::math::Affine2::from_translation(Vec2::new(
            100.0, 50.0,
        )));
        world.spawn((node, transform, InheritedVisibility::HIDDEN, BlocksTaps));

        let mut query =
            world.query_filtered::<(&ComputedNode, &UiGlobalTransform, &InheritedVisibility), With<BlocksTaps>>();
        let panels = query.iter(&world);
        assert!(!panels
            .into_iter()
            .any(|(n, t, v)| v.get() && n.contains_point(*t, Vec2::new(100.0, 50.0))));

        // And once visible, the same rect does block.
        world.spawn((node, transform, InheritedVisibility::VISIBLE, BlocksTaps));
        let mut query =
            world.query_filtered::<(&ComputedNode, &UiGlobalTransform, &InheritedVisibility), With<BlocksTaps>>();
        let panels = query.iter(&world);
        assert!(panels
            .into_iter()
            .any(|(n, t, v)| v.get() && n.contains_point(*t, Vec2::new(100.0, 50.0))));
    }
}
