//! Being held (Death and Capture, S3): while the party is captive, one page
//! says who has them, what they will get back and who got away, with the
//! day's choices below it ([`varif_core::World::pressing_page`]).
//!
//! It opens once the fight has played out and covers the whole screen. A
//! talk with the captor is over the page's place, so the page waits for it
//! to end. A choice the day has no room for is greyed out and says why.
//!
//! The guards at a gate use the same page to ask for an answer
//! ([`varif_core::law`]), and so do robbers on the road
//! ([`varif_core::robbers`]).
//!
//! PLACEHOLDER styling, as the closing page has.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use varif_core::{CaptivePage, Command};

use super::fight::FightScreen;
use super::hud::{BlocksTaps, BUTTON, INK};
use super::journal::{DIM, PAGE};
use crate::game::playback::PlaybackQueue;
use crate::game::travel::HudNote;
use crate::game::{GameCommand, GameSet, GameWorld, Mode};
use crate::input::{read_pointer, PointerGesture};

/// The widest the text runs, in logical pixels. PLACEHOLDER.
const PAGE_WIDTH: f32 = 560.0;

/// The whole page, and what it was built from.
#[derive(Component)]
pub struct CaptivePanel(CaptivePage);

/// A choice that can be made now.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct CaptiveButton(pub Command);

/// Where what just happened is told.
#[derive(Component)]
struct CaptiveNote;

pub struct CaptivityPlugin;

impl Plugin for CaptivityPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PointerGesture>()
            .add_systems(
                Update,
                press_captive_buttons
                    .in_set(GameSet::Input)
                    .after(read_pointer),
            )
            .add_systems(
                Update,
                (show_captive_page, show_note)
                    .chain()
                    .in_set(GameSet::Presentation)
                    .run_if(resource_exists::<GameWorld>),
            );
    }
}

/// Opens the page while the party is held, keeps it up to date, and closes
/// it for a talk and when they are free.
fn show_captive_page(
    mut commands: Commands,
    game: Res<GameWorld>,
    mode: Res<State<Mode>>,
    fight: Option<Res<FightScreen>>,
    queue: Option<Res<PlaybackQueue>>,
    panels: Query<(Entity, &CaptivePanel)>,
) {
    let world = &game.0;
    let playing =
        fight.is_some_and(|fight| fight.playing()) || queue.is_some_and(|queue| queue.0.busy());
    let hidden = playing
        || world.fight.is_some()
        || world.conversation.is_some()
        || world.pylgrym_dead()
        || matches!(mode.get(), Mode::Title | Mode::Editor);
    let page = world.pressing_page().filter(|_| !hidden);
    let mut up = false;
    for (panel, shown) in &panels {
        if Some(&shown.0) == page.as_ref() {
            up = true;
        } else {
            commands.entity(panel).despawn();
        }
    }
    if let (Some(page), false) = (page, up) {
        spawn_page(&mut commands, page);
    }
}

fn words(text: impl Into<String>, size: f32, colour: Color) -> impl Bundle {
    (
        Text::new(text),
        TextFont::from_font_size(size),
        TextColor(colour),
        TextLayout::justify(Justify::Center),
    )
}

fn spawn_page(commands: &mut Commands, page: CaptivePage) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                row_gap: Val::Px(8.0),
                padding: UiRect::all(Val::Px(16.0)),
                ..default()
            },
            BackgroundColor(PAGE),
            // Above the HUD, below the journal and the closing page.
            GlobalZIndex(15),
            BlocksTaps,
            Name::new("Captive page"),
        ))
        .with_children(|panel| {
            panel.spawn(words(page.title.clone(), 32.0, INK));
            panel
                .spawn(Node {
                    max_width: Val::Px(PAGE_WIDTH),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: Val::Px(6.0),
                    margin: UiRect::vertical(Val::Px(10.0)),
                    ..default()
                })
                .with_children(|text| {
                    for line in &page.lines {
                        text.spawn(words(line.clone(), 17.0, INK));
                    }
                });
            for option in &page.choices {
                let colour = if option.why_not.is_some() { DIM } else { INK };
                let mut button = panel.spawn((
                    Node {
                        max_width: Val::Px(PAGE_WIDTH),
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        padding: UiRect::axes(Val::Px(18.0), Val::Px(9.0)),
                        ..default()
                    },
                    BackgroundColor(BUTTON),
                    children![words(option.label.clone(), 16.0, colour)],
                ));
                match &option.why_not {
                    Some(why) => {
                        button.with_child(words(why.clone(), 13.0, DIM));
                    }
                    None => {
                        button.insert(CaptiveButton(option.command.clone()));
                    }
                }
            }
            panel.spawn((words("", 14.0, DIM), CaptiveNote));
        })
        .insert(CaptivePanel(page));
}

/// A tap on one of the page's choices.
fn press_captive_buttons(
    mut gestures: MessageReader<PointerGesture>,
    windows: Query<&Window, With<PrimaryWindow>>,
    buttons: Query<(&CaptiveButton, &ComputedNode, &UiGlobalTransform)>,
    mut orders: MessageWriter<GameCommand>,
) {
    let scale = windows.single().map_or(1.0, Window::scale_factor);
    for gesture in gestures.read() {
        let PointerGesture::Tap { at } = gesture else {
            continue;
        };
        let pressed = buttons
            .iter()
            .find(|(_, node, transform)| node.contains_point(**transform, *at * scale));
        if let Some((button, ..)) = pressed {
            orders.write(GameCommand(button.0.clone()));
        }
    }
}

/// The HUD's note is behind the page, so the page repeats it.
fn show_note(note: Option<Res<HudNote>>, mut shown: Query<&mut Text, With<CaptiveNote>>) {
    let text = note.and_then(|note| note.0.clone()).unwrap_or_default();
    for mut line in &mut shown {
        if line.0 != text {
            line.0.clone_from(&text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::first_leg;
    use crate::{InsertWorld, VarifGamePlugins, View};
    use bevy::input::mouse::MouseWheel;
    use bevy::time::TimeUpdateStrategy;
    use std::time::Duration;
    use varif_core::{CaptiveChoice, CaptorKind, DebugCommand, LawChoice, World as VarifWorld};

    fn game(world: VarifWorld) -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            VarifGamePlugins { view: View::TwoD },
        ))
        .init_resource::<ButtonInput<MouseButton>>()
        .init_resource::<ButtonInput<KeyCode>>()
        .add_message::<MouseWheel>()
        .init_asset::<Image>()
        .init_asset::<Mesh>()
        .init_asset::<StandardMaterial>()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            100,
        )))
        .insert_world(world);
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        app.update();
        app.world_mut()
            .resource_mut::<NextState<Mode>>()
            .set(Mode::Strategic);
        run(&mut app, 4);
        app
    }

    /// Runs until whatever is playing has played out.
    fn run(app: &mut App, frames: usize) {
        for _ in 0..frames {
            app.update();
        }
        for _ in 0..400 {
            let mut queue = app.world_mut().resource_mut::<PlaybackQueue>();
            queue.0.continue_after_card();
            if !queue.0.busy() {
                break;
            }
            app.update();
        }
        app.update();
    }

    fn send(app: &mut App, command: Command) {
        app.world_mut().write_message(GameCommand(command));
        run(app, 2);
    }

    fn world(app: &App) -> &VarifWorld {
        &app.world().resource::<GameWorld>().0
    }

    fn panels(app: &mut App) -> usize {
        let world = app.world_mut();
        let mut panels = world.query_filtered::<(), With<CaptivePanel>>();
        panels.iter(world).count()
    }

    fn open(app: &mut App) -> Vec<Command> {
        let world = app.world_mut();
        let mut buttons = world.query::<&CaptiveButton>();
        buttons.iter(world).map(|b| b.0.clone()).collect()
    }

    /// Taps the button for `choice`, laid out by hand as no UI layout runs
    /// here.
    fn press(app: &mut App, choice: CaptiveChoice) {
        let world = app.world_mut();
        let (entity, _) = world
            .query::<(Entity, &CaptiveButton)>()
            .iter(world)
            .find(|(_, button)| button.0 == Command::Captive(choice.clone()))
            .expect("the button is there");
        let mut button = world.entity_mut(entity);
        button.get_mut::<ComputedNode>().unwrap().size = Vec2::new(100.0, 40.0);
        *button.get_mut::<UiGlobalTransform>().unwrap() =
            UiGlobalTransform::from_translation(Vec2::new(200.0, 200.0));
        world.write_message(PointerGesture::Tap {
            at: Vec2::new(210.0, 205.0),
        });
        run(app, 4);
    }

    /// The page is up for as long as the party is held, by its own buttons
    /// it always ends, and it makes room for a talk with the captor.
    #[test]
    fn the_page_is_up_until_the_party_is_free() {
        let mut app = game(first_leg());
        assert_eq!(panels(&mut app), 0);
        let people = &world(&app).people;
        let captor = people.iter().position(|p| p.key == "jonnoj").unwrap();
        let capture = DebugCommand::Capture {
            kind: CaptorKind::Family,
            by: Some(varif_core::PersonId(captor as u32)),
            away: vec![],
        };
        send(&mut app, Command::Debug(capture));
        assert!(world(&app).is_held());
        assert_eq!(panels(&mut app), 1);

        press(&mut app, CaptiveChoice::Talk);
        if world(&app).conversation.is_some() {
            assert_eq!(panels(&mut app), 0);
            send(&mut app, Command::EndConversation);
        }
        assert_eq!(panels(&mut app), 1);
        assert_eq!(
            open(&mut app),
            [Command::Captive(CaptiveChoice::Wait)],
            "one thing a day"
        );
        for _ in 0..12 {
            if !world(&app).is_held() {
                break;
            }
            press(&mut app, CaptiveChoice::Wait);
        }
        assert!(!world(&app).is_held());
        assert_eq!(panels(&mut app), 0);
    }

    /// The guards at a gate ask on the same page, and an answer closes it.
    #[test]
    fn the_guards_at_a_gate_ask_on_the_page() {
        let mut app = game(crate::load_game_world("../../data/world").unwrap());
        let town = world(&app).find_place("sthepenhall").unwrap();
        let go = DebugCommand::Teleport {
            place: town,
            site: None,
        };
        send(&mut app, Command::Debug(go));
        let theft = varif_core::CrimeReport {
            kind: "theft".to_string(),
            offender: world(&app).player_id().unwrap(),
            victim: None,
            place: Some(town),
        };
        send(&mut app, Command::RecordCrime(theft));
        send(&mut app, Command::Debug(DebugCommand::MeetGuards));
        assert!(world(&app).is_stopped());
        assert_eq!(panels(&mut app), 1);
        let answers = open(&mut app);
        assert!(answers.contains(&Command::AnswerGuards(LawChoice::GiveUp)));
        send(&mut app, Command::AnswerGuards(LawChoice::TurnBack));
        assert_eq!(panels(&mut app), 0);
    }
}
