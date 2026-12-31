//! Looking up at the night sky (Night Sky Spec, plan step U4). A player with
//! a Star Chart presses [`STARGAZE_KEY`] at night, or the HUD's button, and
//! the view tilts up from wherever it was to look round the sky from the
//! party's own eyes. The same key, the button or Esc brings it back down.
//!
//! - **The rig is never touched**, as in a talk ([`super::talk`]).
//!   [`Stargaze`] is laid over [`CameraRig`] and any talk framing, and once
//!   it has eased away the view is exactly the one it began from. Read the
//!   view as drawn from [`super::talk::Looking`].
//! - **The chart** draws its lines and names once the view is up
//!   ([`super::star_chart`]).
//! - **It stands still.** The walking keys, V and the wheel do nothing
//!   meanwhile. Mouse look, a right drag or a finger looks round.
//! - **It ends by itself** as soon as it could not be begun: at dawn, under
//!   cloud, when the chart is gone, or when a fight, a talk, a page or the
//!   map takes the screen.
//!
//! Everything here only reads the world.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use varif_core::{Command, World as VarifWorld};

use super::look::{LookGate, PointerMode};
use super::params::MouseAndKeys;
use super::rig::{CameraRig, RigMode, TURN_PER_PIXEL};
use super::sky_light::{clouded, SkyLight};
use crate::game::playback::PlaybackQueue;
use crate::game::travel::{HudAction, HudNote};
use crate::game::{GameCommand, GameSet, GameWorld};
use crate::input::PointerGesture;
use crate::render::palette::LightMode;

/// The key that looks up, and down again.
pub const STARGAZE_KEY: KeyCode = KeyCode::KeyN;

/// How wide the view is, in degrees across the shown canvas. PLACEHOLDER.
pub const STARGAZE_FOV: f32 = 60.0;

/// The lowest and highest the view looks, in degrees above the horizon.
/// PLACEHOLDER: short of straight up, so the view never flips.
pub const STARGAZE_HEIGHT: (f32, f32) = (5.0, 85.0);

/// How high it looks to begin with, in degrees. PLACEHOLDER.
pub const FIRST_HEIGHT: f32 = 45.0;

/// How long the view takes to go up, or to come back, in seconds.
/// PLACEHOLDER.
pub const EASE_SECONDS: f32 = 0.6;

/// The key that lets an hour pass while looking up.
pub const HOUR_KEY: KeyCode = KeyCode::KeyT;

/// How long the chart's lines and names take to show once the view is up, or
/// to go, in seconds. PLACEHOLDER.
pub const CHART_SECONDS: f32 = 0.5;

/// Why the party cannot look at the stars now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoStargaze {
    Daylight,
    NoChart,
    Overcast,
    /// Something else has the screen.
    Busy,
}

impl NoStargaze {
    /// What the HUD says. Nothing when what is in the way shows by itself.
    pub fn note(self) -> Option<&'static str> {
        match self {
            NoStargaze::Daylight => Some("The stars are not out"),
            NoStargaze::NoChart => Some("Need a Star Chart"),
            NoStargaze::Overcast => Some("Too overcast to read the stars"),
            NoStargaze::Busy => None,
        }
    }
}

/// Whether the party may look at the stars under `light`. `busy` is anything
/// else that has the screen: a fight, a talk, a page, the map, or the queue
/// playing.
pub fn may_stargaze(world: &VarifWorld, light: &SkyLight, busy: bool) -> Result<(), NoStargaze> {
    if busy {
        Err(NoStargaze::Busy)
    } else if !world.carries_star_chart() {
        Err(NoStargaze::NoChart)
    } else if light.mode != LightMode::Night {
        Err(NoStargaze::Daylight)
    } else if light.weather.is_some_and(|weather| clouded(weather.sky)) {
        Err(NoStargaze::Overcast)
    } else {
        Ok(())
    }
}

/// The look at the sky, laid over the view it began from.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct Stargaze {
    open: bool,
    /// The heading, clockwise from north, and the height looked at, both in
    /// degrees.
    yaw: f32,
    height: f32,
    /// How far up the view has gone, 0 to 1.
    share: f32,
    /// How much of the chart's lines and names shows, 0 to 1.
    chart: f32,
}

impl Stargaze {
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Looks up, along the heading `yaw`. A view still on its way down goes
    /// back to where it was looking.
    pub fn open(&mut self, yaw: f32) {
        if self.share == 0.0 {
            self.yaw = yaw;
            self.height = FIRST_HEIGHT;
        }
        self.open = true;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    /// Lets `seconds` of the way up or down pass.
    pub fn ease(&mut self, seconds: f32) {
        let way = if self.open { seconds } else { -seconds };
        self.share = (self.share + way / EASE_SECONDS).clamp(0.0, 1.0);
        if self.share == 1.0 || !self.open {
            self.chart = (self.chart + way / CHART_SECONDS).clamp(0.0, 1.0);
        }
    }

    /// How much of the chart's lines and names shows, 0 to 1
    /// ([`super::star_chart`]).
    pub fn chart(&self) -> f32 {
        self.chart
    }

    /// Looks right and down by `by` screen pixels, as [`CameraRig::turn`].
    pub fn turn(&mut self, by: Vec2) {
        let (low, high) = STARGAZE_HEIGHT;
        self.yaw = (self.yaw + by.x * TURN_PER_PIXEL).rem_euclid(360.0);
        self.height = (self.height - by.y * TURN_PER_PIXEL).clamp(low, high);
    }

    #[cfg(test)]
    pub(crate) fn look_at(&mut self, yaw: f32, height: f32) {
        (self.yaw, self.height) = (yaw.rem_euclid(360.0), height);
    }

    /// The rig that looks at the sky, and how far the view has come to it
    /// from the one below, 0 to 1. `None` when it is wholly below.
    pub fn sight(&self) -> Option<(CameraRig, f32)> {
        let rig = CameraRig {
            mode: RigMode::FirstPerson,
            yaw: self.yaw,
            pitch: -self.height,
            ..default()
        };
        (self.share > 0.0).then_some((rig, self.share))
    }

    /// The view `below`, a rig and its field of view in degrees, as it is
    /// with this over it. It is in first person from half way.
    pub fn over(&self, below: (CameraRig, f32)) -> (CameraRig, f32) {
        let Some((sky, share)) = self.sight() else {
            return below;
        };
        // Slow at both ends, as `tactical::blend_pose` moves the camera.
        let share = share * share * (3.0 - 2.0 * share);
        let (rig, fov) = below;
        // The short way round.
        let turn = (sky.yaw - rig.yaw + 180.0).rem_euclid(360.0) - 180.0;
        let seen = CameraRig {
            mode: if share < 0.5 { rig.mode } else { sky.mode },
            yaw: (rig.yaw + turn * share).rem_euclid(360.0),
            pitch: rig.pitch + (sky.pitch - rig.pitch) * share,
            ..rig
        };
        (seen, fov + (STARGAZE_FOV - fov) * share)
    }
}

/// What decides whether the party may look at the stars.
#[derive(SystemParam)]
pub(crate) struct StarGate<'w> {
    game: Option<Res<'w, GameWorld>>,
    light: Option<Res<'w, SkyLight>>,
    queue: Option<Res<'w, PlaybackQueue>>,
    gate: LookGate<'w>,
}

impl StarGate<'_> {
    /// See [`may_stargaze`].
    fn may(&self) -> Result<(), NoStargaze> {
        let (Some(game), Some(light)) = (&self.game, &self.light) else {
            return Err(NoStargaze::Busy);
        };
        let playing = self.queue.as_ref().is_some_and(|queue| queue.0.busy());
        may_stargaze(&game.0, light, playing || !self.gate.may_reach())
    }
}

/// Adds looking up to the 3D view.
pub(crate) fn build_stargaze(app: &mut App) {
    app.init_resource::<Stargaze>()
        .add_message::<GameCommand>()
        .add_systems(
            Update,
            press_stargaze
                .in_set(GameSet::Input)
                // Esc ends the look and leaves the pointer as it was.
                .after(super::look::switch_pointer_mode),
        );
}

/// Looks up or down again when the player asks, or lets an hour pass.
fn press_stargaze(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut actions: MessageReader<HudAction>,
    gate: StarGate,
    rig: Option<Res<CameraRig>>,
    mut gaze: ResMut<Stargaze>,
    mut note: Option<ResMut<HudNote>>,
    mut commands: MessageWriter<GameCommand>,
) {
    let pressed = |key| keys.as_ref().is_some_and(|keys| keys.just_pressed(key));
    let (mut button, mut hour) = (false, pressed(HOUR_KEY));
    for action in actions.read() {
        button |= *action == HudAction::Stargaze;
        hour |= *action == HudAction::PassHour;
    }
    if gaze.open {
        if button || pressed(STARGAZE_KEY) || pressed(KeyCode::Escape) {
            gaze.close();
        } else if hour {
            commands.write(GameCommand(Command::Wait { hours: 1 }));
        }
        return;
    }
    if !button && !pressed(STARGAZE_KEY) {
        return;
    }
    let words = match gate.may() {
        Ok(()) => {
            gaze.open(rig.map_or(0.0, |rig| rig.yaw));
            None
        }
        Err(NoStargaze::Busy) => return,
        Err(why) => why.note(),
    };
    if let Some(note) = note.as_mut() {
        note.set_if_neq(HudNote(words.map(str::to_string)));
    }
}

/// Looks round the sky, eases the view up and down, and ends the look when
/// the party may not look any longer.
pub(crate) fn follow_the_sky(
    time: Res<Time>,
    input: MouseAndKeys,
    pointer: Option<Res<PointerMode>>,
    mut drags: MessageReader<PointerGesture>,
    gate: StarGate,
    strategy: Option<Res<super::strategy::StrategyView>>,
    (mut gaze, mut note): (ResMut<Stargaze>, Option<ResMut<HudNote>>),
) {
    let mut next = *gaze;
    // The sky is held by a finger, so it follows the drag.
    let dragged: Vec2 = drags
        .read()
        .filter_map(|gesture| match gesture {
            PointerGesture::Drag { by } => Some(-*by),
            _ => None,
        })
        .sum();
    if next.open {
        if let Err(why) = gate.may() {
            next.close();
            if let (Some(note), Some(words)) = (note.as_mut(), why.note()) {
                note.0 = Some(words.to_string());
            }
        }
    }
    if next.open {
        let right = input
            .buttons
            .is_some_and(|buttons| buttons.pressed(MouseButton::Right));
        let looking = pointer.is_some_and(|mode| *mode == PointerMode::Look);
        let moved = input.motion.filter(|_| right || looking);
        next.turn(dragged + moved.map_or(Vec2::ZERO, |motion| motion.delta));
    }
    next.ease(time.delta_secs());
    // The map has a camera of its own.
    if strategy.is_some_and(|strategy| strategy.active) {
        next = Stargaze::default();
    }
    gaze.set_if_neq(next);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::party_model::PartyModel;
    use super::super::rig::EYE_HEIGHT;
    use super::super::strategy::StrategyHud;
    use super::super::tests::stream_in;
    use super::*;
    use crate::game::level::tests::{press_hud, three_d_app_with};
    use crate::game::level::{ActiveBubble, FreeWalk};
    use crate::game::testing::first_leg;
    use crate::game::travel::JournalOpen;
    use crate::render::camera::WorldCamera;
    use bevy::input::mouse::AccumulatedMouseMotion;
    use varif_core::{trade_book, Climates, SkyState, WorldCell, STAR_CHART};

    /// Midnight in Sthepenhall under `sky`, with a Star Chart.
    pub(crate) fn midnight(sky: SkyState) -> VarifWorld {
        let mut world = first_leg();
        world.minute = 0;
        world.weather_override = Some(sky);
        let player = world.player_id().unwrap();
        let sheet = world.people[player.index()].sheet.as_mut().unwrap();
        sheet.carry(trade_book().good(STAR_CHART).unwrap().item.clone());
        world
    }

    fn lose_the_chart(world: &mut VarifWorld) {
        let chart = trade_book().good(STAR_CHART).unwrap();
        for sheet in world.people.iter_mut().filter_map(|p| p.sheet.as_mut()) {
            sheet.inventory.retain(|item| !chart.is(item));
        }
    }

    #[test]
    fn it_takes_a_chart_a_clear_night_and_nothing_else_going_on() {
        let climates = Climates::parse(super::super::sky_light::WEATHER_RON).unwrap();
        let may = |world: &VarifWorld, busy| {
            may_stargaze(world, &SkyLight::of(world, Some(&climates)), busy)
        };
        for sky in [SkyState::Clear, SkyState::Haze] {
            assert_eq!(may(&midnight(sky), false), Ok(()), "{sky:?}");
        }
        for sky in [SkyState::Overcast, SkyState::Rain, SkyState::Snow] {
            assert_eq!(may(&midnight(sky), false), Err(NoStargaze::Overcast));
        }
        let mut world = midnight(SkyState::Clear);
        assert_eq!(may(&world, true), Err(NoStargaze::Busy));
        world.minute = 12 * 60;
        assert_eq!(may(&world, false), Err(NoStargaze::Daylight));
        world.minute = 0;
        lose_the_chart(&mut world);
        assert_eq!(may(&world, false), Err(NoStargaze::NoChart));
    }

    #[test]
    fn it_looks_no_lower_than_the_horizon_and_never_flips() {
        let mut gaze = Stargaze::default();
        gaze.open(350.0);
        gaze.turn(Vec2::new(200.0, -9_000.0));
        gaze.ease(EASE_SECONDS);
        let (rig, _) = gaze.sight().unwrap();
        assert!((rig.yaw - 20.0).abs() < 1e-3, "{}", rig.yaw);
        assert_eq!(rig.pitch, -85.0);
        gaze.turn(Vec2::new(0.0, 9_000.0));
        assert_eq!(gaze.sight().unwrap().0.pitch, -5.0);
    }

    /// The camera's place and turn, and the field of view across the canvas.
    fn seen(app: &mut App) -> (Transform, f32) {
        let world = app.world_mut();
        let camera = world
            .query_filtered::<&Transform, With<WorldCamera>>()
            .single(world);
        let camera = *camera.expect("one world camera");
        let fov = world.run_system_cached(|looking: super::super::talk::Looking| looking.look().1);
        (camera, fov.unwrap())
    }

    pub(crate) fn press(app: &mut App, key: KeyCode) {
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.press(key);
        app.update();
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.reset_all();
    }

    /// Long enough for the view to come to rest, and the chart to show.
    pub(crate) fn settle(app: &mut App) {
        for _ in 0..20 {
            app.update();
        }
    }

    pub(crate) fn open(app: &App) -> bool {
        app.world().resource::<Stargaze>().is_open()
    }

    fn note(app: &App) -> Option<String> {
        app.world().resource::<HudNote>().0.clone()
    }

    fn party_shows(app: &mut App) -> bool {
        let world = app.world_mut();
        let mut party = world.query_filtered::<&Visibility, With<PartyModel>>();
        *party.single(world).unwrap() != Visibility::Hidden
    }

    fn place(app: &App) -> (Option<WorldCell>, Vec2) {
        let cell = app.world().resource::<ActiveBubble>().party_cell();
        (cell, app.world().resource::<FreeWalk>().offset)
    }

    #[test]
    fn n_looks_up_from_either_view_and_goes_back_to_it_exactly() {
        let mut app = three_d_app_with(midnight(SkyState::Clear));
        // The camera keeps clear of the ground, so all of it is there first.
        stream_in(&mut app);
        for mode in [RigMode::ThirdPerson, RigMode::FirstPerson] {
            let rig = {
                let mut rig = app.world_mut().resource_mut::<CameraRig>();
                rig.set_mode(mode);
                rig.yaw = 200.0;
                *rig
            };
            settle(&mut app);
            let (before, stood) = (seen(&mut app), place(&app));
            assert_eq!(party_shows(&mut app), mode == RigMode::ThirdPerson);
            // The button and Esc do as the key does.
            for (up, down) in [
                (KeyCode::KeyN, Some(KeyCode::KeyN)),
                (KeyCode::KeyN, Some(KeyCode::Escape)),
                (KeyCode::KeyN, None),
            ] {
                press(&mut app, up);
                assert!(open(&app), "{mode:?}");
                assert_ne!(seen(&mut app), before, "on the way");
                settle(&mut app);
                let (camera, fov) = seen(&mut app);
                let ahead = camera.rotation * Vec3::NEG_Z;
                let height = ahead.y.asin().to_degrees();
                assert!((height - FIRST_HEIGHT).abs() < 1e-2, "{height}");
                assert_eq!(fov, STARGAZE_FOV);
                if mode == RigMode::FirstPerson {
                    let moved = camera.translation.distance(before.0.translation);
                    assert!(moved < 0.02, "the eye stays at {EYE_HEIGHT} m: {moved}");
                }
                assert!(!party_shows(&mut app));
                match down {
                    Some(key) => press(&mut app, key),
                    None => press_hud(&mut app, HudAction::Stargaze),
                }
                assert!(!open(&app));
                settle(&mut app);
                assert_eq!(seen(&mut app), before, "{mode:?}");
                assert_eq!(*app.world().resource::<CameraRig>(), rig);
                assert_eq!(place(&app), stood);
            }
        }
    }

    #[test]
    fn looking_up_the_party_stands_still_and_the_mouse_looks_round() {
        let mut app = three_d_app_with(midnight(SkyState::Clear));
        // The eye stands on the ground, so it is there first.
        stream_in(&mut app);
        press(&mut app, KeyCode::KeyN);
        settle(&mut app);
        let (before, stood) = (seen(&mut app), place(&app));
        let world = app.world_mut();
        let mut huds = world.query_filtered::<&Text, With<StrategyHud>>();
        let hint = &huds.single(world).unwrap().0;
        assert!(hint.contains("N to look down"), "{hint}");
        let rig = *app.world().resource::<CameraRig>();
        for key in [KeyCode::KeyW, KeyCode::ArrowLeft, KeyCode::KeyV] {
            for _ in 0..5 {
                let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
                keys.press(key);
                app.update();
            }
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            keys.reset_all();
        }
        assert_eq!((seen(&mut app), place(&app)), (before, stood));
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Right);
        app.insert_resource(AccumulatedMouseMotion {
            delta: Vec2::new(100.0, -40.0),
        });
        app.update();
        app.insert_resource(AccumulatedMouseMotion::default());
        let gaze = app.world().resource::<Stargaze>();
        assert_eq!(gaze.height, FIRST_HEIGHT + 40.0 * TURN_PER_PIXEL);
        assert_eq!(gaze.yaw, 100.0 * TURN_PER_PIXEL);
        // A finger pulls the sky after it.
        app.world_mut().write_message(PointerGesture::Drag {
            by: Vec2::new(100.0, -40.0),
        });
        app.update();
        let gaze = app.world().resource::<Stargaze>();
        assert!((gaze.height - FIRST_HEIGHT).abs() < 1e-3);
        assert_eq!(*app.world().resource::<CameraRig>(), rig);
    }

    #[test]
    fn a_refusal_says_why() {
        let mut app = three_d_app_with(midnight(SkyState::Overcast));
        press(&mut app, KeyCode::KeyN);
        assert!(!open(&app));
        assert_eq!(
            note(&app).as_deref(),
            Some("Too overcast to read the stars")
        );
        lose_the_chart(&mut app.world_mut().resource_mut::<GameWorld>().0);
        press(&mut app, KeyCode::KeyN);
        assert_eq!(note(&app).as_deref(), Some("Need a Star Chart"));
    }

    #[test]
    fn it_ends_by_itself_when_the_party_may_look_no_longer() {
        type Change = fn(&mut App);
        fn world(app: &mut App) -> Mut<'_, GameWorld> {
            app.world_mut().resource_mut::<GameWorld>()
        }
        let changes: [(&str, Change, Option<&str>); 6] = [
            (
                "dawn",
                |app| world(app).0.minute = 12 * 60,
                Some("The stars are not out"),
            ),
            (
                "cloud",
                |app| world(app).0.weather_override = Some(SkyState::Rain),
                Some("Too overcast to read the stars"),
            ),
            (
                "the chart sold",
                |app| lose_the_chart(&mut world(app).0),
                Some("Need a Star Chart"),
            ),
            (
                "a talk",
                |app| {
                    let bren = world(app).0.person_by_key("bren");
                    world(app).0.conversation = bren;
                },
                None,
            ),
            (
                "a page",
                |app| app.world_mut().resource_mut::<JournalOpen>().0 = true,
                None,
            ),
            ("the map", |app| press_hud(app, HudAction::ToggleMap), None),
        ];
        for (what, change, words) in changes {
            let mut app = three_d_app_with(midnight(SkyState::Clear));
            let rig = *app.world().resource::<CameraRig>();
            press(&mut app, KeyCode::KeyN);
            settle(&mut app);
            assert!(open(&app), "{what}");
            change(&mut app);
            settle(&mut app);
            assert!(!open(&app), "{what}");
            assert_eq!(note(&app).as_deref(), words, "{what}");
            assert_eq!(*app.world().resource::<CameraRig>(), rig, "{what}");
        }
    }

    /// A fight takes the view from the sky.
    #[test]
    fn a_fight_ends_it() {
        // At Yhlgrym's market, where someone stands near.
        let mut world = midnight(SkyState::Clear);
        let at = world.find_place("yhlgrym").unwrap();
        world.party_site = world.place(at).unwrap().find_site("market");
        (world.party_at, world.party_pos) = (at, None);
        for member in world.people.iter_mut().filter(|p| p.in_party) {
            member.at = at;
        }
        let near = world.nearby_npcs().into_iter();
        let foe = near.filter(|&id| !world.person(id).unwrap().in_party);
        let person = foe.min().expect("someone near");
        let mut app = three_d_app_with(world);
        press(&mut app, KeyCode::KeyN);
        settle(&mut app);
        assert!(open(&app));
        app.world_mut()
            .write_message(GameCommand(Command::BeginFight { person }));
        settle(&mut app);
        assert!(app.world().resource::<GameWorld>().0.fight.is_some());
        assert!(!open(&app));
    }
}
