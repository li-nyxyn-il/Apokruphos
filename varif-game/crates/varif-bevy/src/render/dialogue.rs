//! The dialogue overlay (design, "The view mode is computed from the core"
//! and "Inside a place", view side). It shows over whichever view is under
//! it while the world holds a conversation: who is talking, what they say,
//! and what the player can say back, as placeholder bevy_ui on the screen
//! camera.
//!
//! The overlay only reads the core. A choice sends `Say`, and Leave sends
//! `EndConversation`. The core decides when the talk is over, and the panel
//! hides when it is, after showing any farewell for a moment.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use varif_core::text::tongue_note;
use varif_core::{Command, Event, World as VarifWorld};

use super::hud::{BlocksTaps, BUTTON, INK, PANEL};
use crate::game::{CoreEvent, GameCommand, GameSet, GameWorld, Mode, WorldGeneration};
use crate::input::PointerGesture;

/// Real seconds a farewell stays up once the talk is over. PLACEHOLDER.
pub const FAREWELL_SECONDS: f32 = 3.0;

/// The farewell on show after a talk, if any.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
struct Parting(Option<Farewell>);

#[derive(Clone, Debug, PartialEq)]
struct Farewell {
    name: String,
    line: String,
    seconds_left: f32,
}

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
/// bucket when it has one. Under the line, or in place of it, is what stands
/// between their tongues ([`tongue_note`]), or the warning before a grave act. `None` when no one is talking.
pub fn talk_view(world: &VarifWorld) -> Option<(String, String, Vec<String>)> {
    let id = world.conversation?;
    let name = world.person(id)?.name.clone();
    // A blank line is a default tree's opening: the NPC says nothing first.
    // Plain dots, as Bevy's built-in font has no ellipsis.
    let mut line = world.npc_line().unwrap_or_else(|| "...".to_string());
    if let Some(warning) = world.talk_warning() {
        line = warning;
    } else if let Some(note) = tongue_note(world, id) {
        line = if world.understanding(id).can_talk() {
            format!("{line}\n({note})")
        } else {
            note
        };
    }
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
            .init_resource::<Parting>()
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
                (keep_farewell, show_talk)
                    .chain()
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
        DespawnOnEnter(Mode::Title),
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
    buttons: Query<'w, 's, (&'static TalkButton, &'static mut Node), Without<DialoguePanel>>,
}

/// Takes up the farewell someone says as the player leaves them, and lets
/// go of it after [`FAREWELL_SECONDS`], or at once when a new talk or a
/// fight begins or another world is loaded.
fn keep_farewell(
    time: Res<Time>,
    game: Res<GameWorld>,
    generation: Res<WorldGeneration>,
    mut events: MessageReader<CoreEvent>,
    mut parting: ResMut<Parting>,
) {
    let mut next = parting.0.clone();
    if let Some(farewell) = &mut next {
        farewell.seconds_left -= time.delta_secs();
    }
    let mut said = None;
    for CoreEvent(event) in events.read() {
        match event {
            Event::Said { person, reply, .. } if !reply.trim().is_empty() => {
                said = Some((*person, reply.clone()));
            }
            Event::ConversationEnded { person } => {
                if let Some((_, line)) = said.take().filter(|(speaker, _)| speaker == person) {
                    next = game.0.person(*person).map(|speaker| Farewell {
                        name: speaker.name.clone(),
                        line,
                        seconds_left: FAREWELL_SECONDS,
                    });
                }
            }
            _ => said = None,
        }
    }
    let over = game.0.conversation.is_some() || game.0.fight.is_some() || generation.is_changed();
    let next = next.filter(|farewell| farewell.seconds_left > 0.0 && !over);
    parting.set_if_neq(Parting(next));
}

/// Shows the overlay while someone talks, with what they say and the
/// choices on offer, then their farewell, and hides it once that is over.
fn show_talk(
    mut commands: Commands,
    game: Res<GameWorld>,
    added: Query<(), Added<DialoguePanel>>,
    parting: Res<Parting>,
    mut shown: Local<Option<(String, String, Vec<String>)>>,
    talk_nodes: TalkNodes,
) {
    let TalkNodes {
        mut panels,
        mut speakers,
        mut lines,
        lists,
        mut buttons,
    } = talk_nodes;
    if !game.is_changed() && !parting.is_changed() && added.is_empty() {
        return;
    }
    let farewell = parting.0.as_ref();
    let view = talk_view(&game.0)
        .or_else(|| farewell.map(|f| (f.name.clone(), f.line.clone(), Vec::new())));
    // There is nobody left to leave once the farewell is said.
    let leave = if game.0.conversation.is_some() {
        Display::Flex
    } else {
        Display::None
    };
    for (button, mut node) in &mut buttons {
        if *button == TalkButton::Leave && node.display != leave {
            node.display = leave;
        }
    }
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
    use bevy::time::TimeUpdateStrategy;
    use std::time::Duration;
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
    /// and, with no farewell to show, hides the overlay.
    #[test]
    fn talking_to_bren_shows_his_name_his_line_and_what_to_say() {
        let (mut app, bren) = beside_bren();
        assert!(!panel_shown(&mut app));
        assert_eq!(talk_view(core(&app)), None);
        app.world_mut()
            .resource_mut::<GameWorld>()
            .0
            .dialogue
            .retain(|line| line.bucket != varif_core::Bucket::Farewell);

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

    fn node_shown<C: Component + PartialEq>(app: &mut App, wanted: C) -> bool {
        let world = app.world_mut();
        world
            .query::<(&C, &Node)>()
            .iter(world)
            .any(|(found, node)| *found == wanted && node.display != Display::None)
    }

    fn give_bren_a_farewell(app: &mut App, bren: PersonId) {
        let mut game = app.world_mut().resource_mut::<GameWorld>();
        let bren = &mut game.0.people[bren.index()];
        bren.tree = None;
        bren.dialogue.push(varif_core::DialogueLine {
            bucket: varif_core::Bucket::Farewell,
            text: "Farewell.".to_string(),
            reply: "Mind the ice.".to_string(),
        });
    }

    /// The talk is over in the core at once; the farewell stays up a moment
    /// with nothing to press, then the overlay goes.
    #[test]
    fn a_farewell_stays_up_a_moment_after_leaving() {
        let (mut app, bren) = beside_bren();
        give_bren_a_farewell(&mut app, bren);
        talk_to(&mut app, bren);
        assert!(node_shown(&mut app, TalkButton::Leave));

        press(&mut app, TalkButton::Leave);
        assert_eq!(core(&app).conversation, None);
        assert!(panel_shown(&mut app));
        assert_eq!(text_of::<SpeakerText>(&mut app), "Bren");
        assert_eq!(text_of::<LineText>(&mut app), "Mind the ice.");
        assert!(choices(&mut app).is_empty());
        assert!(!node_shown(&mut app, TalkButton::Leave));

        // Bevy's clock moves at most a quarter second a frame.
        let step = Duration::from_millis(250);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(step));
        let frames = (FAREWELL_SECONDS / step.as_secs_f32()).ceil() as usize;
        run(&mut app, frames / 2);
        assert!(panel_shown(&mut app), "still up half way");
        run(&mut app, frames / 2 + 2);
        assert!(!panel_shown(&mut app));
    }

    /// Talking again at once shows the talk, not the last farewell.
    #[test]
    fn a_new_talk_takes_the_place_of_a_farewell() {
        let (mut app, bren) = beside_bren();
        give_bren_a_farewell(&mut app, bren);
        talk_to(&mut app, bren);
        press(&mut app, TalkButton::Leave);
        talk_to(&mut app, bren);
        assert_ne!(text_of::<LineText>(&mut app), "Mind the ice.");
        assert!(!choices(&mut app).is_empty());
        assert!(node_shown(&mut app, TalkButton::Leave));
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

    /// Without a shared tongue the panel says why, in place of a line, and
    /// offers the greeting alone.
    #[test]
    fn the_panel_says_why_there_is_nothing_to_say() {
        let (mut app, bren) = beside_bren();
        let mut game = app.world_mut().resource_mut::<GameWorld>();
        let player = game.0.player_id().unwrap();
        let sheet = game.0.people[player.index()].sheet.as_mut().unwrap();
        sheet.tongues = vec![varif_core::Tongue::Koloudian];
        talk_to(&mut app, bren);
        let line = text_of::<LineText>(&mut app);
        assert!(line.starts_with("You have no tongue in common."), "{line}");
        assert_eq!(choices(&mut app), ["(Greet them.)"]);
    }
}
