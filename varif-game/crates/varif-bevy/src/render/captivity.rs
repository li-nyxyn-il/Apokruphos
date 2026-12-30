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
//! ([`varif_core::robbers`]), and a companion who would leave
//! ([`varif_core::staying`]). The pages of the company, where the player
//! picks who goes with them ([`varif_core::company`]), of its captives and of
//! the dead ([`varif_core::burial`]) look the same, but open from the bar and
//! close again.
//!
//! PLACEHOLDER styling, as the closing page has.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use varif_core::{CaptivePage, Command};

use super::fight::FightScreen;
use super::hud::{BlocksTaps, BUTTON, INK};
use super::journal::{PageScroll, DIM, PAGE};
use crate::game::camp_trip;
use crate::game::playback::PlaybackQueue;
use crate::game::travel::{perform_actions, HudAction, HudNote, PartyPageOpen};
use crate::game::{GameCommand, GameSet, GameWorld, Mode};
use crate::input::{read_pointer, PageGesture, PointerGesture};

/// The widest the text runs, in logical pixels. PLACEHOLDER.
const PAGE_WIDTH: f32 = 560.0;

/// The whole page, and what it was built from.
#[derive(Component)]
pub struct CaptivePanel(Shown);

/// The page, and whether it can be closed: one that waits for an answer
/// cannot.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    page: CaptivePage,
    /// What it offers beside its choices: things the front end does.
    acts: Vec<(HudAction, &'static str)>,
    closes: bool,
}

/// A choice that can be made now.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct CaptiveButton(pub Command);

/// Something the front end does ([`camp_trip::acts`]).
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActButton(pub HudAction);

/// Where what just happened is told.
#[derive(Component)]
struct CaptiveNote;

pub struct CaptivityPlugin;

impl Plugin for CaptivityPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PointerGesture>()
            .add_message::<PageGesture>()
            .add_message::<HudAction>()
            .add_systems(
                Update,
                press_captive_buttons
                    .in_set(GameSet::Input)
                    .after(read_pointer)
                    .before(perform_actions),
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
    party: Option<Res<PartyPageOpen>>,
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
    let pressing = world.pressing_page().map(|page| Shown {
        page,
        acts: Vec::new(),
        closes: false,
    });
    let looked_at = || {
        let open = party?.0?;
        Some(Shown {
            page: open.of(world)?,
            acts: camp_trip::acts(open, world),
            closes: true,
        })
    };
    let page = pressing.or_else(looked_at).filter(|_| !hidden);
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

fn spawn_page(commands: &mut Commands, shown: Shown) {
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
                overflow: Overflow::scroll_y(),
                ..default()
            },
            (PageScroll, ScrollPosition::default()),
            BackgroundColor(PAGE),
            // Above the HUD, below the journal and the closing page.
            GlobalZIndex(15),
            BlocksTaps,
            Name::new("Captive page"),
        ))
        .with_children(|screen| {
            // In the middle of the screen, or from its top when it is longer.
            let mut column = screen.spawn(Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                flex_shrink: 0.0,
                row_gap: Val::Px(8.0),
                margin: UiRect::vertical(Val::Auto),
                padding: UiRect::all(Val::Px(16.0)),
                ..default()
            });
            column.with_children(|panel| spawn_column(panel, &shown));
        })
        .insert(CaptivePanel(shown));
}

/// A plain button of a page.
fn plain(label: &'static str) -> impl Bundle {
    (
        Node {
            padding: UiRect::axes(Val::Px(18.0), Val::Px(9.0)),
            ..default()
        },
        BackgroundColor(BUTTON),
        children![words(label, 16.0, INK)],
    )
}

fn spawn_column(panel: &mut ChildSpawnerCommands, shown: &Shown) {
    let page = &shown.page;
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
    for (act, label) in &shown.acts {
        panel.spawn((plain(label), ActButton(*act)));
    }
    if shown.closes {
        // Pressed with a page open, it closes the page.
        panel.spawn((plain("Close"), ActButton(HudAction::Captives)));
    }
    panel.spawn((words("", 14.0, DIM), CaptiveNote));
}

/// A tap on one of the page's choices. A page opened from the bar has the
/// pointer to itself, so its taps come as [`PageGesture`]s.
fn press_captive_buttons(
    mut gestures: MessageReader<PointerGesture>,
    mut page_gestures: MessageReader<PageGesture>,
    windows: Query<&Window, With<PrimaryWindow>>,
    buttons: Query<(&CaptiveButton, &ComputedNode, &UiGlobalTransform)>,
    acts: Query<(&ActButton, &ComputedNode, &UiGlobalTransform)>,
    mut orders: MessageWriter<GameCommand>,
    mut actions: MessageWriter<HudAction>,
) {
    let scale = windows.single().map_or(1.0, Window::scale_factor);
    let taps = gestures.read().filter_map(|gesture| match gesture {
        PointerGesture::Tap { at } => Some(*at),
        _ => None,
    });
    let page_taps = page_gestures.read().filter_map(|gesture| match gesture {
        PageGesture::Tap { at } => Some(*at),
        _ => None,
    });
    for at in taps.chain(page_taps) {
        let at = at * scale;
        let pressed = buttons
            .iter()
            .find(|(_, node, transform)| node.contains_point(**transform, at));
        if let Some((button, ..)) = pressed {
            orders.write(GameCommand(button.0.clone()));
        }
        let act = acts
            .iter()
            .find(|(_, node, to)| node.contains_point(**to, at));
        if let Some((act, ..)) = act {
            actions.write(act.0);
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
    use crate::game::travel::SelectedPlace;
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
        let wanted = Command::Captive(choice);
        tap(app, move |button| button.0 == wanted);
    }

    /// Clicks the mouse on the button `wanted` picks.
    fn tap(app: &mut App, wanted: impl Fn(&CaptiveButton) -> bool) {
        let world = app.world_mut();
        let (entity, _) = world
            .query::<(Entity, &CaptiveButton)>()
            .iter(world)
            .find(|(_, button)| wanted(button))
            .expect("the button is there");
        let mut button = world.entity_mut(entity);
        button.get_mut::<ComputedNode>().unwrap().size = Vec2::new(100.0, 40.0);
        *button.get_mut::<UiGlobalTransform>().unwrap() =
            UiGlobalTransform::from_translation(Vec2::new(200.0, 200.0));
        let mut windows = world.query::<&mut Window>();
        let mut window = windows.single_mut(world).unwrap();
        window.set_cursor_position(Some(Vec2::new(210.0, 205.0)));
        let mut mouse = world.resource_mut::<ButtonInput<MouseButton>>();
        mouse.press(MouseButton::Left);
        app.update();
        let mut mouse = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
        mouse.release(MouseButton::Left);
        mouse.clear();
        run(app, 4);
    }

    /// The page is up for as long as the party is held, by its own buttons
    /// it always ends, and it makes room for a talk with the captor.
    #[test]
    fn the_page_is_up_until_the_party_is_free() {
        let mut app = game(first_leg());
        assert_eq!(panels(&mut app), 0);
        let people = &world(&app).people;
        let captor = people.iter().position(|p| p.key == "jhonnohj").unwrap();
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

    /// The party's own captives are on the same page, opened and closed from
    /// the bar, and gone with the last of them.
    #[test]
    fn the_party_looks_at_its_captives() {
        let mut app = game(crate::load_game_world("../../data/world").unwrap());
        let person = world(&app).person_by_key("stablehand-maphlia-leukes");
        let person = person.unwrap();
        send(
            &mut app,
            Command::Debug(DebugCommand::TakeCaptive { person }),
        );
        assert_eq!(panels(&mut app), 0);
        for up in [1, 0, 1] {
            app.world_mut().write_message(HudAction::Captives);
            run(&mut app, 3);
            assert_eq!(panels(&mut app), up);
        }
        let deal = varif_core::CaptiveDeal::Release;
        let release = Command::Captives { person, deal };
        assert!(open(&mut app).contains(&release));
        tap(&mut app, |button| button.0 == release);
        assert!(world(&app).captives().is_empty());
        assert_eq!(panels(&mut app), 0);
    }

    fn act(app: &mut App, action: HudAction) {
        app.world_mut().write_message(action);
        run(app, 4);
    }

    /// What the open page offers that is no command.
    fn offered(app: &mut App) -> Vec<HudAction> {
        let world = app.world_mut();
        let mut acts = world.query::<&ActButton>();
        let acts = acts.iter(world).map(|act| act.0);
        acts.filter(|act| *act != HudAction::Captives).collect()
    }

    /// Setting out by the map with a camp standing asks once whether to pack
    /// it up. Left, it can be made for like a place; packed, the party goes
    /// back to it by itself and on from there.
    #[test]
    fn setting_out_asks_about_the_camp() {
        let mut world = first_leg();
        for road in &mut world.roads {
            road.encounter_chance = 0;
        }
        let falls = world.find_place("falls").unwrap();
        let atzhaim = world.find_place("atzhaim").unwrap();
        world
            .apply(Command::Debug(DebugCommand::Provision { days: 8 }))
            .unwrap();
        let time = varif_core::GameMinutes::from_hours(1);
        world.apply(Command::Travel { to: falls, time }).unwrap();
        world.apply(Command::MakeCamp).unwrap();
        let mut app = game(world);
        app.world_mut().resource_mut::<SelectedPlace>().0 = Some(atzhaim);
        run(&mut app, 2);

        act(&mut app, HudAction::Travel);
        assert!(
            self::world(&app).camped,
            "nothing happens before the answer"
        );
        assert_eq!(
            offered(&mut app),
            [HudAction::PackFirst, HudAction::LeaveStanding]
        );
        act(&mut app, HudAction::LeaveStanding);
        assert_eq!(panels(&mut app), 0);
        let stands = self::world(&app)
            .standing_camp
            .clone()
            .expect("a camp stands");
        let far = |app: &App| self::world(app).journey.map(|j| j.walked);
        assert!(far(&app) > stands.stands.journey.map(|j| j.walked));

        // Not asked again until the company has met.
        refresh(&mut app);
        let before = far(&app);
        act(&mut app, HudAction::Travel);
        assert_eq!(panels(&mut app), 0);
        assert!(far(&app) != before);

        // The camp's own page makes it the destination.
        act(&mut app, HudAction::Camp);
        assert_eq!(offered(&mut app), [HudAction::ToCamp]);
        act(&mut app, HudAction::ToCamp);
        for _ in 0..12 {
            refresh(&mut app);
            if !self::world(&app).camped {
                act(&mut app, HudAction::Travel);
            }
        }
        assert!(self::world(&app).camped, "back in the camp");
        assert_eq!(self::world(&app).standing_camp, None);

        // Away on foot, then the map: the question is asked once more.
        let split = varif_core::Split::ByHeads;
        send(&mut app, Command::LeaveCamp { split });
        refresh(&mut app);
        send(
            &mut app,
            Command::Travel {
                to: falls,
                time: varif_core::GameMinutes::from_hours(4),
            },
        );
        app.world_mut().resource_mut::<SelectedPlace>().0 = Some(atzhaim);
        run(&mut app, 2);
        act(&mut app, HudAction::Travel);
        act(&mut app, HudAction::PackFirst);
        for _ in 0..12 {
            refresh(&mut app);
            if self::world(&app).standing_camp.is_some() {
                act(&mut app, HudAction::Travel);
            }
        }
        let after = self::world(&app);
        assert!(after.standing_camp.is_none() && !after.camped);
        assert!(after.away() && far(&app) > stands.stands.journey.map(|j| j.walked));
        assert_eq!(
            app.world().resource::<SelectedPlace>().0,
            Some(atzhaim),
            "and on to where it was going"
        );
    }

    /// Rests everyone, so that a long walk is not refused.
    fn refresh(app: &mut App) {
        let mut game = app.world_mut().resource_mut::<GameWorld>();
        for sheet in game.0.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
            (sheet.health, sheet.fatigue) = (100, 100);
        }
    }

    /// The player picks who goes with them on the same kind of page, which
    /// stays up for the next choice.
    #[test]
    fn who_goes_is_chosen_on_the_company_page() {
        let mut world = first_leg();
        world.party_site = None;
        let donold = world.person_by_key("donold").unwrap();
        assert!(world.going().contains(&donold));
        let gate = world.place(world.party_at).unwrap().sites.iter();
        let gate = { gate }.position(|site| site.kind == varif_core::SiteKind::Gate);
        world.party_site = gate.map(|at| varif_core::SiteId(at as u32));
        let mut app = game(world);
        app.world_mut().write_message(HudAction::Company);
        run(&mut app, 3);
        assert_eq!(panels(&mut app), 1);
        let left = Command::GoWith { people: vec![] };
        tap(&mut app, |button| button.0 == left);
        assert!(!self::world(&app).going().contains(&donold));
        assert_eq!(panels(&mut app), 1);
        let taken = Command::GoWith {
            people: vec![donold],
        };
        assert_eq!(open(&mut app), [taken]);
        app.world_mut().write_message(HudAction::Company);
        run(&mut app, 3);
        assert_eq!(panels(&mut app), 0);
    }

    /// Whoever waits for those on an errand sees them come: the page is put
    /// away, as the clock stands still behind it.
    #[test]
    fn waiting_for_an_errand_puts_the_company_page_away() {
        let mut world = first_leg();
        let falls = world.find_place("falls").unwrap();
        let time = varif_core::GameMinutes::from_hours(1);
        world.apply(Command::Travel { to: falls, time }).unwrap();
        let donold = world.person_by_key("donold").unwrap();
        let mut app = game(world);
        app.world_mut().write_message(HudAction::Company);
        run(&mut app, 3);
        let task = varif_core::Task::Scout;
        let people = vec![donold];
        let sends = Command::SendOut { people, task };
        assert!(!open(&mut app).contains(&Command::WaitForErrand));
        tap(&mut app, |button| button.0 == sends);
        assert_eq!(panels(&mut app), 1, "there may be more to send");
        let before = self::world(&app).absolute_minute();
        tap(&mut app, |button| button.0 == Command::WaitForErrand);
        assert!(self::world(&app).absolute_minute() >= before + 30);
        assert_eq!(panels(&mut app), 0);
    }

    /// The evening in camp has a page too, where the player says who does
    /// what. It stays up from one choice to the next.
    #[test]
    fn the_work_of_a_camp_is_given_out_on_the_evening_page() {
        let mut world = first_leg();
        world.camped = true;
        let mut app = game(world);
        app.world_mut().write_message(HudAction::Evening);
        run(&mut app, 3);
        assert_eq!(panels(&mut app), 1);
        for job in varif_core::Job::ALL {
            let gives = |command: &Command| matches!(command, Command::SetJob { job: Some(takes), .. } if *takes == job);
            let offered = open(&mut app).into_iter().find(gives).unwrap();
            tap(&mut app, |button| button.0 == offered);
            assert_eq!(self::world(&app).working(job).len(), 1, "{job:?}");
            assert_eq!(panels(&mut app), 1);
            // Free again for the next of them.
            let Command::SetJob { person, .. } = offered else {
                unreachable!()
            };
            send(&mut app, Command::SetJob { person, job: None });
        }
        app.world_mut().write_message(HudAction::Evening);
        run(&mut app, 3);
        assert_eq!(panels(&mut app), 0);
    }

    /// The evening can go on a talk by the fire, which opens as any
    /// conversation does and puts the page away.
    #[test]
    fn a_talk_by_the_fire_opens_from_the_evening_page() {
        let mut world = first_leg();
        world.camped = true;
        let donold = world.person_by_key("donold").unwrap();
        let mut app = game(world);
        app.world_mut().write_message(HudAction::Evening);
        run(&mut app, 3);
        let sit = Command::SitWith { person: donold };
        assert!(open(&mut app).contains(&sit));
        tap(&mut app, |button| button.0 == sit);
        assert_eq!(panels(&mut app), 0);
        let (name, line, choices) = crate::render::dialogue::talk_view(self::world(&app)).unwrap();
        assert_eq!(name, self::world(&app).person(donold).unwrap().name);
        assert!(!line.is_empty() && !choices.is_empty());
        send(&mut app, Command::EndConversation);
        assert_eq!(panels(&mut app), 0);
        app.world_mut().write_message(HudAction::Evening);
        run(&mut app, 3);
        assert_eq!(panels(&mut app), 1);
        assert!(!open(&mut app).contains(&sit), "not a second time");
    }

    /// A companion who has had enough asks on the same page, which waits for
    /// the player's answer.
    #[test]
    fn a_companion_who_would_leave_waits_for_an_answer() {
        let mut world = first_leg();
        let person = world.person_by_key("donold").unwrap();
        world.asking = Some(varif_core::Asking {
            person,
            cause: varif_core::Cause::Spirits,
            back: false,
        });
        let mut app = game(world);
        run(&mut app, 3);
        assert_eq!(panels(&mut app), 1);
        let promise = Command::AnswerCompanion(varif_core::Answer::Promise);
        assert!(open(&mut app).contains(&promise));
        tap(&mut app, |button| button.0 == promise);
        assert_eq!(panels(&mut app), 0);
        assert!(self::world(&app).party_ids().contains(&person));
    }

    /// The dead have a page of their own, opened the same way.
    #[test]
    fn the_dead_are_tended_from_their_page() {
        let mut app = game(crate::load_game_world("../../data/world").unwrap());
        let person = world(&app).person_by_key("stablehand-maphlia-leukes");
        let person = person.unwrap();
        send(&mut app, Command::Debug(DebugCommand::LeaveBody { person }));
        assert_eq!(panels(&mut app), 0);
        app.world_mut().write_message(HudAction::Dead);
        run(&mut app, 3);
        assert_eq!(panels(&mut app), 1);
        let bury = Command::TendDead {
            person,
            tend: varif_core::Tend::LayToRest {
                how: varif_core::Rest::Grave,
                at_dawn: false,
            },
        };
        tap(&mut app, |button| button.0 == bury);
        assert_eq!(world(&app).marks.len(), 1);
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
