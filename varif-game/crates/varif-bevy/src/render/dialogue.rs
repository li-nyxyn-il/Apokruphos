//! The dialogue overlay (design, "The view mode is computed from the core"
//! and "Inside a place", view side). It shows over whichever view is under
//! it while the world holds a conversation: who is talking, what they say,
//! and what the player can say back, as placeholder bevy_ui on the screen
//! camera.
//!
//! The overlay only reads the core. A choice sends `Say`, and Leave sends
//! `EndConversation`. The core decides when the talk is over, and the panel
//! hides when it is.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use varif_core::{Command, World as VarifWorld};

use super::hud::{BlocksTaps, BUTTON, INK, PANEL};
use crate::game::{GameCommand, GameSet, GameWorld, Mode};
use crate::input::PointerGesture;

/// The overlay's panel.
#[derive(Component)]
pub struct DialoguePanel;

/// The name of who the player is talking to.
#[derive(Component)]
pub struct SpeakerText;

/// What they say now.
#[derive(Component)]
pub struct LineText;

/// The box the choices are laid out in.
#[derive(Component)]
pub struct ChoiceList;

/// A button on the overlay and what it does.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum TalkButton {
    /// Say the choice at this place in `World::dialogue_options`.
    Say(usize),
    /// Leave the conversation.
    Leave,
}

/// What the overlay shows for the conversation in `world`: the speaker's
/// name, their line, and the player's choices, a choice labelled by its
/// bucket when it has one. `None` when no one is talking.
pub fn talk_view(world: &VarifWorld) -> Option<(String, String, Vec<String>)> {
    let id = world.conversation?;
    let name = world.person(id)?.name.clone();
    // A blank line is a default tree's opening: the NPC says nothing first.
    // Plain dots, as Bevy's built-in font has no ellipsis.
    let line = world.npc_line().unwrap_or_else(|| "...".to_string());
    let choices = world
        .dialogue_options(id)
        .into_iter()
        .map(|option| {
            if option.label.is_empty() {
                option.text
            } else {
                format!("[{}] {}", option.label, option.text)
            }
        })
        .collect();
    Some((name, line, choices))
}

/// The dialogue overlay.
pub struct DialoguePlugin;

impl Plugin for DialoguePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PointerGesture>()
            .add_systems(
                OnExit(Mode::Title),
                spawn_panel.run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                press_talk_buttons
                    .in_set(GameSet::Input)
                    .after(crate::input::read_pointer)
                    .run_if(resource_exists::<GameWorld>),
            )
            .add_systems(
                Update,
                show_talk
                    .in_set(GameSet::Presentation)
                    .run_if(resource_exists::<GameWorld>),
            );
    }
}

fn talk_button(button: TalkButton, words: String) -> impl Bundle {
    (
        Node {
            padding: UiRect::axes(Val::Px(12.0), Val::Px(8.0)),
            ..default()
        },
        BackgroundColor(BUTTON),
        button,
        children![(
            Text::new(words),
            TextFont::from_font_size(16.0),
            TextColor(INK),
        )],
    )
}

/// The overlay, hidden until someone talks. ASSUMPTION: placeholder layout,
/// across the lower part of the screen, above the HUD bar.
fn spawn_panel(mut commands: Commands) {
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Percent(5.0),
            right: Val::Percent(5.0),
            bottom: Val::Px(64.0),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(10.0),
            padding: UiRect::all(Val::Px(14.0)),
            display: Display::None,
            ..default()
        },
        BackgroundColor(PANEL),
        DialoguePanel,
        BlocksTaps,
        Name::new("Dialogue overlay"),
        children![
            (
                Text::new(""),
                TextFont::from_font_size(18.0),
                TextColor(INK),
                SpeakerText,
            ),
            (
                Text::new(""),
                TextFont::from_font_size(16.0),
                TextColor(INK),
                LineText,
            ),
            (
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(6.0),
                    ..default()
                },
                ChoiceList,
            ),
            talk_button(TalkButton::Leave, "Leave".to_string()),
        ],
    ));
}

/// The dialogue panel, its speaker and line, and the list of choices.
#[derive(SystemParam)]
struct TalkNodes<'w, 's> {
    panels: Query<'w, 's, &'static mut Node, With<DialoguePanel>>,
    speakers: Query<'w, 's, &'static mut Text, (With<SpeakerText>, Without<LineText>)>,
    lines: Query<'w, 's, &'static mut Text, (With<LineText>, Without<SpeakerText>)>,
    lists: Query<'w, 's, (Entity, Option<&'static Children>), With<ChoiceList>>,
}

/// Shows the overlay while someone talks, with what they say and the
/// choices on offer, and hides it once the talk is over.
fn show_talk(
    mut commands: Commands,
    game: Res<GameWorld>,
    added: Query<(), Added<DialoguePanel>>,
    mut shown: Local<Option<(String, String, Vec<String>)>>,
    talk_nodes: TalkNodes,
) {
    let TalkNodes {
        mut panels,
        mut speakers,
        mut lines,
        lists,
    } = talk_nodes;
    if !game.is_changed() && added.is_empty() {
        return;
    }
    let view = talk_view(&game.0);
    let display = if view.is_some() {
        Display::Flex
    } else {
        Display::None
    };
    for mut node in &mut panels {
        if node.display != display {
            node.display = display;
        }
    }
    if *shown == view && added.is_empty() {
        return;
    }
    let (name, line, choices) = view.clone().unwrap_or_default();
    for mut text in &mut speakers {
        text.0.clone_from(&name);
    }
    for mut text in &mut lines {
        text.0.clone_from(&line);
    }
    for (list, buttons) in &lists {
        for button in buttons.into_iter().flatten() {
            commands.entity(*button).despawn();
        }
        commands.entity(list).with_children(|list| {
            for (line, words) in choices.iter().enumerate() {
                list.spawn(talk_button(TalkButton::Say(line), words.clone()));
            }
        });
    }
    *shown = view;
}

/// A tap on a shown overlay button says that choice, or leaves.
fn press_talk_buttons(
    mut gestures: MessageReader<PointerGesture>,
    game: Res<GameWorld>,
    windows: Query<&Window, With<PrimaryWindow>>,
    buttons: Query<(
        &TalkButton,
        &ComputedNode,
        &UiGlobalTransform,
        &InheritedVisibility,
    )>,
    mut commands: MessageWriter<GameCommand>,
) {
    let (Ok(window), true) = (windows.single(), game.0.conversation.is_some()) else {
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
        let command = match pressed.map(|(button, ..)| *button) {
            Some(TalkButton::Say(line)) => Command::Say { line },
            Some(TalkButton::Leave) => Command::EndConversation,
            None => continue,
        };
        commands.write(GameCommand(command));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::messages;
    use crate::game::CoreEvent;
    use crate::render::hud::{HudButton, HudPlugin};
    use crate::render::view2d::people::tests::{
        into_yhlgrym, person, put_party, short_of_bren, tap,
    };
    use crate::render::view2d::town::view::{core, run, town_app_with};
    use varif_core::{Event, PersonId};

    /// Yhlgrym with the HUD and the overlay, the party beside Bren.
    fn beside_bren() -> (App, PersonId) {
        let mut app = town_app_with(|app| {
            app.add_plugins((HudPlugin, DialoguePlugin));
        });
        into_yhlgrym(&mut app);
        let beside = short_of_bren(&app, 1);
        put_party(&mut app, beside);
        let bren = person(core(&app), "bren");
        (app, bren)
    }

    fn talk_to(app: &mut App, id: PersonId) {
        app.world_mut()
            .write_message(GameCommand(Command::Interact { person: id }));
        run(app, 2);
        assert_eq!(core(app).conversation, Some(id));
    }

    fn panel_shown(app: &mut App) -> bool {
        let world = app.world_mut();
        world
            .query_filtered::<&Node, With<DialoguePanel>>()
            .single(world)
            .unwrap()
            .display
            != Display::None
    }

    fn text_of<C: Component>(app: &mut App) -> String {
        let world = app.world_mut();
        world
            .query_filtered::<&Text, With<C>>()
            .single(world)
            .unwrap()
            .0
            .clone()
    }

    /// The words on each choice button, in order.
    fn choices(app: &mut App) -> Vec<String> {
        let world = app.world_mut();
        let mut buttons: Vec<(usize, Entity)> = world
            .query::<(Entity, &TalkButton)>()
            .iter(world)
            .filter_map(|(entity, button)| match button {
                TalkButton::Say(line) => Some((*line, entity)),
                TalkButton::Leave => None,
            })
            .collect();
        buttons.sort();
        buttons
            .into_iter()
            .map(|(_, button)| {
                let children = world.entity(button).get::<Children>().unwrap().to_vec();
                children
                    .iter()
                    .find_map(|child| world.entity(*child).get::<Text>())
                    .unwrap()
                    .0
                    .clone()
            })
            .collect()
    }

    /// Lays `button` out by hand, as no UI layout runs here, and taps it.
    fn press(app: &mut App, button: TalkButton) {
        let world = app.world_mut();
        let entity = world
            .query::<(Entity, &TalkButton)>()
            .iter(world)
            .find(|(_, found)| **found == button)
            .map(|(entity, _)| entity)
            .unwrap();
        let mut entity = world.entity_mut(entity);
        entity.get_mut::<ComputedNode>().unwrap().size = Vec2::new(200.0, 40.0);
        *entity.get_mut::<UiGlobalTransform>().unwrap() =
            UiGlobalTransform::from_translation(Vec2::new(960.0, 900.0));
        *entity.get_mut::<InheritedVisibility>().unwrap() = InheritedVisibility::VISIBLE;
        tap(app, Vec2::new(960.0, 900.0));
        run(app, 2);
    }

    /// With no one talking there is no overlay. Talking to Bren shows his
    /// name, his line and what to say; while talking the HUD bar offers
    /// nothing and a tap on the town walks nowhere; leaving ends the talk
    /// and hides the overlay.
    #[test]
    fn talking_to_bren_shows_his_name_his_line_and_what_to_say() {
        let (mut app, bren) = beside_bren();
        assert!(!panel_shown(&mut app));
        assert_eq!(talk_view(core(&app)), None);

        talk_to(&mut app, bren);
        assert!(panel_shown(&mut app));
        let world = core(&app);
        let (name, line, said) = talk_view(world).unwrap();
        assert_eq!(name, "Bren");
        assert!(!said.is_empty(), "Bren has something to be asked");
        assert_eq!(said.len(), world.dialogue_options(bren).len());
        assert_eq!(text_of::<SpeakerText>(&mut app), name);
        assert_eq!(text_of::<LineText>(&mut app), line);
        assert_eq!(choices(&mut app), said);

        let world = app.world_mut();
        let bar = world
            .query::<(&HudButton, &Node)>()
            .iter(world)
            .filter(|(_, node)| node.display != Display::None)
            .count();
        assert_eq!(bar, 0, "while talking the HUD bar offers nothing");

        let before = core(&app).party_cell();
        tap(&mut app, Vec2::new(200.0, 200.0));
        run(&mut app, 2);
        assert_eq!(core(&app).party_cell(), before);
        assert!(core(&app).town_walk.is_none());
        assert_eq!(core(&app).conversation, Some(bren));

        press(&mut app, TalkButton::Leave);
        assert_eq!(core(&app).conversation, None);
        assert!(!panel_shown(&mut app));
    }

    #[test]
    fn a_choice_is_said_to_them() {
        let (mut app, bren) = beside_bren();
        talk_to(&mut app, bren);
        let first = world_option(&app, bren, 0);
        press(&mut app, TalkButton::Say(0));
        let said = messages::<CoreEvent>(&app)
            .into_iter()
            .any(|CoreEvent(event)| matches!(event, Event::Said { text, .. } if text == first));
        assert!(said, "Bren was not told {first:?}");
    }

    fn world_option(app: &App, id: PersonId, line: usize) -> String {
        core(app).dialogue_options(id)[line].text.clone()
    }
}
