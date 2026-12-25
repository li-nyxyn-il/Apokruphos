use super::*;
use crate::game::playback::PlaybackPlugin;
use crate::game::testing::first_leg;
use crate::game::{GameLog, GamePlugin, InsertWorld};
use varif_core::{CommandError, Event, ReplayEntry};

/// Every event the app's world gave, in order.
#[derive(Resource, Default)]
struct Seen(Vec<Event>);

fn record(mut incoming: MessageReader<CoreEvent>, mut seen: ResMut<Seen>) {
    seen.0.extend(incoming.read().map(|event| event.0.clone()));
}

fn route_app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, GamePlugin, PlaybackPlugin, TravelPlugin))
        .init_resource::<Seen>()
        .add_systems(Update, record.after(GameSet::Command))
        .insert_world(first_leg());
    app.update();
    app
}

fn press(app: &mut App, action: HudAction) {
    app.world_mut().write_message(action);
    app.update();
}

fn refused(app: &App) -> Vec<CommandError> {
    let messages = app.world().resource::<Messages<CommandRefused>>();
    let mut cursor = messages.get_cursor();
    cursor
        .read(messages)
        .map(|refused| refused.0.clone())
        .collect()
}

fn world(app: &App) -> &VarifWorld {
    &app.world().resource::<GameWorld>().0
}

fn queue(app: &App) -> &PlaybackQueue {
    app.world().resource::<PlaybackQueue>()
}

#[test]
fn sthepenhall_to_atzhaim_by_yhlgrym_matches_the_core() {
    let mut app = route_app();
    let atzhaim = world(&app).find_place("atzhaim").unwrap();
    let yhlgrym = world(&app).find_place("yhlgrym").unwrap();
    app.world_mut().resource_mut::<SelectedPlace>().0 = Some(atzhaim);

    let mut encounters = 0;
    for _ in 0..400 {
        let arrived = world(&app).party_at == atzhaim && world(&app).journey.is_none();
        if queue(&app).0.card().is_some() {
            encounters += 1;
            press(&mut app, HudAction::Continue);
        } else if queue(&app).0.busy() {
            press(&mut app, HudAction::Skip);
        } else if arrived {
            break;
        } else {
            press(&mut app, HudAction::Travel);
            if refused(&app).contains(&CommandError::TooTired) {
                for action in [HudAction::MakeCamp, HudAction::Rest, HudAction::PackUp] {
                    press(&mut app, HudAction::Skip);
                    press(&mut app, action);
                    assert!(refused(&app).is_empty(), "{action:?}: {:?}", refused(&app));
                }
            }
        }
    }
    assert_eq!(world(&app).party_at, atzhaim);
    assert!(world(&app).journey.is_none());

    let seen = &app.world().resource::<Seen>().0;
    // The way went through Yhlgrym, and the road met the party.
    assert!(seen
        .iter()
        .any(|event| matches!(event, Event::Arrived { at, .. } if *at == yhlgrym)));
    assert!(encounters > 0);

    // The CLI applies each command to the world in turn. The same
    // commands from the same start give the same events and world.
    let log = &app.world().resource::<GameLog>().0;
    let mut direct = log.start.clone();
    let mut direct_events = Vec::new();
    for entry in &log.entries {
        let ReplayEntry::Command(command) = entry else {
            panic!("turn-based play logs only commands");
        };
        direct_events.extend(direct.apply(command.clone()).unwrap());
    }
    assert_eq!(&direct_events, seen);
    assert!(&direct == world(&app));
}

/// A walk that would end in the dark stops at good ground before it, once:
/// told to go on, the party goes on.
#[test]
fn the_party_stops_before_dark_once() {
    let mut world = first_leg();
    let gen = crate::render::view3d::ground::built_in_ground(world.game_seed());
    let to = world.find_place("falls").unwrap();
    world.hour = 12;
    let time = LONGEST_ORDER;
    let order = Command::Travel { to, time };
    let mut halt = DuskHalt::default();
    let cut = stop_before_dark(&world, Some(&gen), order.clone(), &mut halt);
    let Command::Travel { time: short, .. } = cut else {
        panic!("still a walk");
    };
    assert!(short < time);
    // Held up on the way, it still means to stop there.
    world.minute += 30;
    let again = stop_before_dark(&world, Some(&gen), order.clone(), &mut halt);
    let left = GameMinutes::new(short.minutes() - 30);
    assert_eq!(again, Command::Travel { to, time: left });
    // There, it goes on.
    let at = 12 * 60 + short.minutes();
    (world.hour, world.minute) = (at / 60, at % 60);
    let on = stop_before_dark(&world, Some(&gen), order.clone(), &mut halt);
    assert_eq!(on, order);
}

#[test]
fn commands_wait_while_the_queue_plays() {
    let mut app = route_app();
    let atzhaim = world(&app).find_place("atzhaim").unwrap();
    app.world_mut().resource_mut::<SelectedPlace>().0 = Some(atzhaim);
    press(&mut app, HudAction::Travel);
    assert!(queue(&app).0.busy());
    let entries = app.world().resource::<GameLog>().0.entries.len();
    press(&mut app, HudAction::MakeCamp);
    assert_eq!(app.world().resource::<GameLog>().0.entries.len(), entries);
}

/// A refusal is noted and cleared by the next thing done; travel with
/// nothing selected says how.
#[test]
fn a_refusal_is_noted_and_cleared_by_the_next_thing_done() {
    let mut app = route_app();
    press(&mut app, HudAction::Rest);
    let note = app.world().resource::<HudNote>().0.clone();
    assert!(note.is_some_and(|note| note.starts_with("Refused:")));
    press(&mut app, HudAction::ToggleClock);
    assert_eq!(app.world().resource::<HudNote>().0, None);

    // Travel with nothing selected says how.
    press(&mut app, HudAction::Travel);
    assert_eq!(
        app.world().resource::<HudNote>().0.as_deref(),
        Some(TravelProblem::NoDestination.note())
    );
}
