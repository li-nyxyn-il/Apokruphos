//! The closing page (Death and Capture, S1): once the Pylgrym is killed, one
//! page in the journal's hand says where, by whom, after how many days and
//! who stood there ([`varif_core::World::closing_page`]), with the saves to
//! go back to below it.
//!
//! It opens once the last round has played out, and covers the whole screen.
//! The world refuses every command by then, so the page needs to hold no
//! keys.
//!
//! PLACEHOLDER styling: plain text on a dark page, as the journal has.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use varif_core::ClosingPage;

use super::fight::FightScreen;
use super::hud::{BlocksTaps, BUTTON, INK};
use super::journal::{DIM, PAGE};
use crate::game::playback::PlaybackQueue;
use crate::game::save::{Autosave, Autosaves, SaveAction, SavePath};
use crate::game::travel::HudNote;
use crate::game::{GameSet, GameWorld, Mode};
use crate::input::{read_pointer, PointerGesture};

/// The widest the text runs, in logical pixels. PLACEHOLDER.
const PAGE_WIDTH: f32 = 520.0;

/// The whole page.
#[derive(Component)]
pub struct ClosingPanel;

/// A button on the page, and what it does.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClosingButton(pub SaveAction);

/// Where a load that failed says so.
#[derive(Component)]
struct ClosingNote;

pub struct ClosingPlugin;

impl Plugin for ClosingPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PointerGesture>()
            .add_message::<SaveAction>()
            .add_systems(
                Update,
                press_closing_buttons
                    .in_set(GameSet::Input)
                    .after(read_pointer),
            )
            .add_systems(
                Update,
                (show_closing_page, show_note)
                    .chain()
                    .in_set(GameSet::Presentation)
                    .run_if(resource_exists::<GameWorld>),
            );
    }
}

/// What there is to go back to.
#[derive(SystemParam)]
struct Saves<'w> {
    autosaves: Option<Res<'w, Autosaves>>,
    path: Option<Res<'w, SavePath>>,
}

impl Saves<'_> {
    /// The page's buttons, top to bottom. A new game is always there, so the
    /// page is never a dead end.
    fn choices(&self) -> Vec<(&'static str, SaveAction)> {
        let files = !cfg!(target_arch = "wasm32");
        let kept = |which| {
            self.autosaves
                .as_ref()
                .is_some_and(|a| a.get(which).is_some())
        };
        let path = self.path.as_ref().filter(|_| files);
        let night = Autosave::LastNight;
        let mut choices = Vec::new();
        if kept(Autosave::BeforeFight) {
            choices.push((
                "Before the fight",
                SaveAction::LoadAuto(Autosave::BeforeFight),
            ));
        }
        if kept(night) || path.is_some_and(|path| path.of(night).exists()) {
            choices.push(("After the last night's sleep", SaveAction::LoadAuto(night)));
        }
        if path.is_some_and(|path| path.0.exists()) {
            choices.push(("Load your save", SaveAction::Load));
        }
        choices.push(("New game", SaveAction::NewGame));
        choices
    }
}

/// Opens the page when the Pylgrym is dead and nothing is still playing out,
/// and closes it when a load or a new game has replaced the world.
fn show_closing_page(
    mut commands: Commands,
    game: Res<GameWorld>,
    mode: Res<State<Mode>>,
    fight: Option<Res<FightScreen>>,
    queue: Option<Res<PlaybackQueue>>,
    saves: Saves,
    panels: Query<Entity, With<ClosingPanel>>,
) {
    let playing =
        fight.is_some_and(|fight| fight.playing()) || queue.is_some_and(|queue| queue.0.busy());
    let page = game
        .0
        .closing_page()
        .filter(|_| !playing && !matches!(mode.get(), Mode::Title | Mode::Editor));
    match page {
        Some(page) if panels.is_empty() => spawn_page(&mut commands, &page, &saves.choices()),
        Some(_) => {}
        None => {
            for panel in &panels {
                commands.entity(panel).despawn();
            }
        }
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

fn spawn_page(commands: &mut Commands, page: &ClosingPage, choices: &[(&str, SaveAction)]) {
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
                row_gap: Val::Px(10.0),
                padding: UiRect::all(Val::Px(16.0)),
                ..default()
            },
            BackgroundColor(PAGE),
            // Above the HUD and the fight, below the FPS readout and the
            // cursor.
            GlobalZIndex(20),
            ClosingPanel,
            BlocksTaps,
            Name::new("Closing page"),
        ))
        .with_children(|panel| {
            panel.spawn(words(page.name.clone(), 32.0, INK));
            panel
                .spawn(Node {
                    max_width: Val::Px(PAGE_WIDTH),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: Val::Px(6.0),
                    margin: UiRect::vertical(Val::Px(14.0)),
                    ..default()
                })
                .with_children(|text| {
                    for line in &page.lines {
                        text.spawn(words(line.clone(), 18.0, INK));
                    }
                });
            for (label, action) in choices {
                panel.spawn((
                    Node {
                        padding: UiRect::axes(Val::Px(18.0), Val::Px(11.0)),
                        ..default()
                    },
                    BackgroundColor(BUTTON),
                    ClosingButton(*action),
                    children![words(*label, 16.0, INK)],
                ));
            }
            panel.spawn((words("", 14.0, DIM), ClosingNote));
        });
}

/// A tap on one of the page's buttons.
fn press_closing_buttons(
    mut gestures: MessageReader<PointerGesture>,
    windows: Query<&Window, With<PrimaryWindow>>,
    buttons: Query<(&ClosingButton, &ComputedNode, &UiGlobalTransform)>,
    mut actions: MessageWriter<SaveAction>,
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
            actions.write(button.0);
        }
    }
}

/// The HUD's note is behind the page, so the page repeats it.
fn show_note(note: Option<Res<HudNote>>, mut shown: Query<&mut Text, With<ClosingNote>>) {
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
    use crate::game::save::{write_in_place, AutosaveFiles};
    use crate::game::testing::first_leg;
    use crate::game::GameCommand;
    use crate::render::hud::HudButton;
    use crate::{InsertWorld, VarifGamePlugins, View};
    use bevy::input::mouse::MouseWheel;
    use bevy::time::TimeUpdateStrategy;
    use std::path::PathBuf;
    use std::time::Duration;
    use varif_core::{Command, DebugCommand, GameSave, MobId, World as VarifWorld};

    /// An empty folder of this test's own, taken away when it is dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let folder = format!("varif-closing-{name}-{}", std::process::id());
            let path = std::env::temp_dir().join(folder);
            std::fs::create_dir_all(&path).unwrap();
            Scratch(path)
        }

        fn save(&self) -> SavePath {
            SavePath(self.0.join("save.ron"))
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    /// The whole game past the title, without a renderer, saving to `path`.
    fn game(path: SavePath) -> App {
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
        .insert_resource(path)
        .insert_resource(AutosaveFiles)
        .insert_world(first_leg());
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        app.update();
        leave_title(&mut app);
        app
    }

    fn leave_title(app: &mut App) {
        app.world_mut()
            .resource_mut::<NextState<Mode>>()
            .set(Mode::Strategic);
        run(app, 4);
    }

    fn run(app: &mut App, frames: usize) {
        for _ in 0..frames {
            app.update();
        }
    }

    fn send(app: &mut App, command: Command) {
        app.world_mut().write_message(GameCommand(command));
        run(app, 2);
    }

    fn world(app: &App) -> &VarifWorld {
        &app.world().resource::<GameWorld>().0
    }

    fn wolves(app: &mut App) {
        let mob = MobId::new("wolf");
        send(app, Command::MeetMobs { mob, count: 2 });
        assert!(world(app).fight.is_some());
    }

    fn slay(app: &mut App) {
        send(app, Command::Debug(DebugCommand::SlayPylgrym));
        assert!(world(app).pylgrym_dead());
    }

    /// Runs until what led up to the death has played out.
    fn play_out(app: &mut App) {
        for _ in 0..200 {
            let mut queue = app.world_mut().resource_mut::<PlaybackQueue>();
            queue.0.continue_after_card();
            if !queue.0.busy() {
                break;
            }
            app.update();
        }
        run(app, 1);
    }

    fn count<C: Component>(app: &mut App) -> usize {
        let world = app.world_mut();
        world.query_filtered::<(), With<C>>().iter(world).count()
    }

    fn offered(app: &mut App) -> Vec<SaveAction> {
        let world = app.world_mut();
        let mut buttons = world.query::<&ClosingButton>();
        buttons.iter(world).map(|button| button.0).collect()
    }

    /// Taps the page's button for `action`, laid out by hand as no UI
    /// layout runs here.
    fn press(app: &mut App, action: SaveAction) {
        let world = app.world_mut();
        let (entity, _) = world
            .query::<(Entity, &ClosingButton)>()
            .iter(world)
            .find(|(_, button)| button.0 == action)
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

    /// Dying opens the page over everything, and "Before the fight" goes
    /// back to exactly the world the fight began in.
    #[test]
    fn before_the_fight_goes_back_to_the_world_as_it_was() {
        let scratch = Scratch::new("before");
        let mut app = game(scratch.save());
        send(&mut app, Command::Wait { hours: 2 });
        let before = world(&app).clone();
        assert_eq!(count::<ClosingPanel>(&mut app), 0);
        wolves(&mut app);
        let file = scratch.save().of(Autosave::BeforeFight);
        let written = GameSave::from_ron(&std::fs::read_to_string(file).unwrap()).unwrap();
        assert_eq!(written.world.absolute_minute(), before.absolute_minute());
        assert!(written.world.fight.is_none());

        slay(&mut app);
        assert_eq!(count::<ClosingPanel>(&mut app), 1);
        press(&mut app, SaveAction::LoadAuto(Autosave::BeforeFight));
        assert!(*world(&app) == before);
        assert_eq!(count::<ClosingPanel>(&mut app), 0);
    }

    /// Autosaves have files of their own, a fight's is not a night's, and
    /// neither touches the player's save. A dead Pylgrym cannot be saved
    /// over it either.
    #[test]
    fn no_autosave_touches_the_players_save() {
        let scratch = Scratch::new("own");
        let path = scratch.save();
        let mut app = game(path.clone());
        app.world_mut().write_message(SaveAction::Save);
        run(&mut app, 2);
        let own = std::fs::read_to_string(&path.0).unwrap();
        assert!(!path.of(Autosave::LastNight).exists());

        let camp = first_leg().find_place("falls").unwrap();
        send(
            &mut app,
            Command::Travel {
                to: camp,
                time: varif_core::GameMinutes::from_hours(1),
            },
        );
        send(&mut app, Command::MakeCamp);
        send(&mut app, Command::Rest);
        let morning = world(&app).clone();
        assert!(path.of(Autosave::LastNight).exists());
        assert!(!path.of(Autosave::BeforeFight).exists());
        wolves(&mut app);
        slay(&mut app);
        app.world_mut().write_message(SaveAction::Save);
        run(&mut app, 2);
        assert_eq!(std::fs::read_to_string(&path.0).unwrap(), own);
        play_out(&mut app);

        assert_eq!(
            offered(&mut app),
            [
                SaveAction::LoadAuto(Autosave::BeforeFight),
                SaveAction::LoadAuto(Autosave::LastNight),
                SaveAction::Load,
                SaveAction::NewGame,
            ]
        );
        press(&mut app, SaveAction::LoadAuto(Autosave::LastNight));
        assert!(*world(&app) == morning);
    }

    /// A new game goes back to the title and the world as it was at first,
    /// and the screens are built once again, not twice.
    #[test]
    fn a_new_game_starts_over() {
        let scratch = Scratch::new("new");
        let mut app = game(scratch.save());
        let buttons = count::<HudButton>(&mut app);
        slay(&mut app);
        // No fight and no save: only a new game is left.
        assert_eq!(offered(&mut app), [SaveAction::NewGame]);
        press(&mut app, SaveAction::NewGame);
        assert_eq!(*app.world().resource::<State<Mode>>().get(), Mode::Title);
        assert!(!world(&app).pylgrym_dead());
        assert!(!world(&app).journey_started);
        assert_eq!(count::<ClosingPanel>(&mut app), 0);
        assert_eq!(count::<HudButton>(&mut app), 0);
        leave_title(&mut app);
        assert_eq!(count::<HudButton>(&mut app), buttons);
    }

    /// A write that fails leaves the file that was there, and nothing beside
    /// it.
    #[test]
    fn a_failed_write_keeps_the_older_file() {
        let scratch = Scratch::new("failed");
        let file = scratch.0.join("save.ron");
        write_in_place(&file, "older").unwrap();
        // The file it writes to first cannot be made.
        let part = scratch.0.join("save.ron.part");
        std::fs::create_dir(&part).unwrap();
        assert!(write_in_place(&file, "newer").is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "older");
        std::fs::remove_dir(&part).unwrap();
        write_in_place(&file, "newer").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "newer");
        assert!(!part.exists());
    }
}
