//! The Star Chart held up to the sky (Night Sky Spec, plan step U5): which
//! constellation the player looks at while [`super::stargaze::Stargaze`] is
//! open, and which one they have picked.
//!
//! - **Aim.** The pointer while it shows, and the middle of the view while
//!   the mouse looks round or there is no pointer. Whichever constellation
//!   is nearest there, and reaches that far, is the one looked at.
//! - **Pick.** A click or a tap picks it, and one on the empty sky lets it
//!   go. Picking one of the night's Akstada sends [`StargazeSelectAkstada`],
//!   which is the way in for whatever the Akstada come to offer. For now it
//!   opens a panel ([`crate::render::stargaze_page`]).
//! - **The hour.** When an hour is let pass, the sky glides on to it
//!   ([`SkyGlide`]) in place of jumping.
//!
//! Only the view knows any of this. The lines between the stars are drawn by
//! [`super::star_pass`].

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use varif_core::{absolute_hour, Akstada, WorldTime};

use super::constellations::{NightLayout, StarSign};
use super::look::PointerMode;
use super::params::CanvasLayout;
use super::sky_light::SkyLight;
use super::stargaze::Stargaze;
use super::talk::Looking;
use crate::game::GameSet;
use crate::input::{Pointer, PointerGesture};
use crate::render::camera::{CanvasFit, CanvasSubPixel, WorldCamera};
use crate::render::hud::{on_panel, BlocksTaps};

/// How long the sky takes to come to the hour the world is at, in seconds.
/// PLACEHOLDER.
pub const GLIDE_SECONDS: f32 = 1.5;

/// The furthest the clock may jump and have the sky glide after it, in
/// minutes.
const LONGEST_GLIDE: i64 = 180;

/// The player picked one of the night's Akstada on the chart.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct StargazeSelectAkstada(pub Akstada);

/// Between the celestial sphere and the shown canvas, as the view is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyLens {
    /// The camera's turn, and the sky's.
    rotation: Quat,
    turn: Mat3,
    /// How far out a canvas pixel is, a metre ahead.
    per_pixel: f32,
    /// The middle of the view, in canvas pixels from the shown corner.
    middle: Vec2,
}

impl SkyLens {
    /// The view across `fov` degrees of a canvas of `size`, which has slid by
    /// `shift` ([`CanvasSubPixel`]).
    pub fn new(rotation: Quat, turn: Mat3, fov: f32, size: UVec2, shift: Vec2) -> SkyLens {
        let half = size.as_vec2() / 2.0;
        SkyLens {
            rotation,
            turn,
            per_pixel: (fov.to_radians() / 2.0).tan() / half.x,
            middle: half - shift,
        }
    }

    /// The direction on the celestial sphere seen at the canvas pixel `at`.
    pub fn toward(&self, at: Vec2) -> Vec3 {
        let out = (at - self.middle) * self.per_pixel;
        let seen = self.rotation * Vec3::new(out.x, -out.y, -1.0).normalize();
        self.turn.transpose() * seen
    }

    /// The canvas pixel a direction on the celestial sphere is seen at, on
    /// the canvas or off it. `None` beside the camera and behind it.
    pub fn canvas_at(&self, dir: Vec3) -> Option<Vec2> {
        let seen = self.rotation.inverse() * (self.turn * dir);
        let ahead = -seen.z;
        (ahead > 0.1).then(|| self.middle + Vec2::new(seen.x, -seen.y) / ahead / self.per_pixel)
    }
}

/// What the player looks at on the chart, and what they have picked.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct StarChart {
    /// Set while any of the chart shows.
    lens: Option<SkyLens>,
    /// The constellation looked at, by its place in [`NightLayout::placed`].
    aimed: Option<usize>,
    /// It is the pointer that looks, not the middle of the view.
    by_pointer: bool,
    picked: Option<StarSign>,
    /// The place of the picked one.
    picked_at: Option<usize>,
}

impl StarChart {
    pub fn lens(&self) -> Option<&SkyLens> {
        self.lens.as_ref()
    }

    /// The one to show brighter, by its place in [`NightLayout::placed`]: the
    /// one looked at, or else the one picked.
    pub fn lit(&self) -> Option<usize> {
        self.aimed.or(self.picked_at)
    }

    /// The one of the night's Akstada that is picked.
    pub fn akstada(&self) -> Option<Akstada> {
        match self.picked {
            Some(StarSign::Major(akstada)) => Some(akstada),
            _ => None,
        }
    }

    /// Whether the pointer is over a constellation, so that a click there
    /// picks it and does not start the mouse looking round.
    pub fn is_pointed_at(&self) -> bool {
        self.by_pointer && self.aimed.is_some()
    }
}

/// How far the sky as drawn is behind the clock.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct SkyGlide {
    last: Option<WorldTime>,
    /// The minutes the sky was behind when it set out.
    from: f32,
    /// The share of the way left, 1 to 0.
    left: f32,
}

fn minutes(time: WorldTime) -> i64 {
    absolute_hour(time) as i64 * 60 + i64::from(time.minute % 60)
}

impl SkyGlide {
    /// The clock is at `time`, and `seconds` have gone by. The minutes the
    /// sky is still behind it: none unless it `may_glide`.
    pub fn follow(&mut self, time: WorldTime, may_glide: bool, seconds: f32) -> f32 {
        let last = self.last.replace(time).unwrap_or(time);
        let jump = minutes(time) - minutes(last);
        if !may_glide || !(0..=LONGEST_GLIDE).contains(&jump) {
            self.left = 0.0;
        } else if jump > 1 {
            // It may still be on its way to the hour before.
            self.from = self.behind() + jump as f32;
            self.left = 1.0;
        } else {
            self.left = (self.left - seconds / GLIDE_SECONDS).max(0.0);
        }
        self.behind()
    }

    fn behind(&self) -> f32 {
        // Slow at both ends.
        self.from * self.left * self.left * (3.0 - 2.0 * self.left)
    }
}

/// Adds aiming and picking to the look at the stars.
pub(crate) fn build_star_chart(app: &mut App) {
    app.init_resource::<StarChart>()
        .init_resource::<SkyGlide>()
        .add_message::<StargazeSelectAkstada>()
        .add_systems(
            Update,
            (pick, open_the_akstada)
                .chain()
                .in_set(GameSet::Input)
                .after(crate::input::read_pointer)
                .after(super::look::switch_pointer_mode),
        );
}

/// The window, the panels over it and the canvas in it.
#[derive(SystemParam)]
pub(crate) struct OverTheSky<'w, 's> {
    windows: Query<'w, 's, &'static Window, With<PrimaryWindow>>,
    panels: Query<
        'w,
        's,
        (
            &'static ComputedNode,
            &'static UiGlobalTransform,
            &'static InheritedVisibility,
        ),
        With<BlocksTaps>,
    >,
    canvas: CanvasLayout<'w>,
}

impl OverTheSky<'_, '_> {
    /// The canvas pixel under a point of the window, in logical pixels.
    /// `None` over a panel and in the bars.
    fn canvas_at(&self, point: Vec2) -> Option<Vec2> {
        let physical = point * self.windows.single().ok()?.scale_factor();
        let size = self.canvas.size.0;
        (!on_panel(&self.panels, physical))
            .then(|| self.canvas.fit.window_to_canvas(physical, size))?
    }
}

/// A click or a tap on the sky picks the constellation there, or lets the
/// last one go.
fn pick(
    mut gestures: MessageReader<PointerGesture>,
    (buttons, pointer): (
        Option<Res<ButtonInput<MouseButton>>>,
        Option<Res<PointerMode>>,
    ),
    gaze: Res<Stargaze>,
    layout: Option<Res<NightLayout>>,
    over: OverTheSky,
    mut chart: ResMut<StarChart>,
    mut selected: MessageWriter<StargazeSelectAkstada>,
) {
    let tapped = gestures.read().filter_map(|gesture| match gesture {
        PointerGesture::Tap { at } => over.canvas_at(*at),
        _ => None,
    });
    let tapped = tapped.last();
    let (true, Some(layout), Some(lens)) = (gaze.is_open(), layout, chart.lens) else {
        return;
    };
    let looking = pointer.is_some_and(|mode| *mode == PointerMode::Look);
    let clicked = buttons.is_some_and(|buttons| buttons.just_pressed(MouseButton::Left));
    let on = if let Some(at) = tapped {
        layout.aimed_at(lens.toward(at))
    } else if looking && clicked && !chart.by_pointer {
        chart.aimed
    } else {
        return;
    };
    match on.and_then(|i| layout.placed.get(i)).map(|p| p.sign) {
        Some(StarSign::Major(akstada)) => {
            selected.write(StargazeSelectAkstada(akstada));
        }
        other => chart.picked = other,
    }
}

/// Opens the panel of an Akstada that was selected.
fn open_the_akstada(
    mut selected: MessageReader<StargazeSelectAkstada>,
    mut chart: ResMut<StarChart>,
) {
    if let Some(StargazeSelectAkstada(akstada)) = selected.read().last() {
        chart.picked = Some(StarSign::Major(*akstada));
    }
}

/// Works out what the player looks at, as the view now is.
pub(crate) fn aim_the_chart(
    looking: Looking,
    (mode, pointer): (Option<Res<PointerMode>>, Option<Res<Pointer>>),
    (sky, layout): (Option<Res<SkyLight>>, Option<Res<NightLayout>>),
    over: OverTheSky,
    shift: Res<CanvasSubPixel>,
    cameras: Query<&Transform, With<WorldCamera>>,
    mut chart: ResMut<StarChart>,
) {
    let gaze = looking.gaze();
    let (Some(sky), Some(layout), Ok(camera)) = (sky, layout, cameras.single()) else {
        return;
    };
    if gaze.chart() == 0.0 && !gaze.is_open() {
        chart.set_if_neq(StarChart::default());
        return;
    }
    let size = over.canvas.size.0;
    let (_, fov) = looking.look();
    let lens = SkyLens::new(camera.rotation, sky.sky_turn, fov, size, shift.0);
    let mut next = StarChart {
        lens: Some(lens),
        ..default()
    };
    if gaze.is_open() {
        let shows = mode.is_none_or(|mode| *mode == PointerMode::Cursor);
        let point = pointer.and_then(|pointer| pointer.at).filter(|_| shows);
        let at = match point {
            Some(point) => over.canvas_at(point),
            None => Some(size.as_vec2() / 2.0),
        };
        next.by_pointer = point.is_some();
        // The lines come first, so nothing is found by its name alone.
        next.aimed = at
            .filter(|_| gaze.chart() > 0.0)
            .and_then(|at| layout.aimed_at(lens.toward(at)));
        next.picked_at = chart
            .picked
            .and_then(|sign| layout.placed.iter().position(|placed| placed.sign == sign));
        next.picked = chart.picked.filter(|_| next.picked_at.is_some());
    }
    chart.set_if_neq(next);
}

/// Where a canvas pixel is in the window, in logical pixels.
pub(crate) fn in_window(fit: &CanvasFit, at: Vec2, scale_factor: f32) -> Vec2 {
    (at * fit.scale as f32 + fit.offset.as_vec2()) / scale_factor
}

#[cfg(test)]
mod tests {
    use super::super::constellations::Placed;
    use super::super::rig::CameraRig;
    use super::super::star_pass::StarsFrame;
    use super::super::stargaze::tests::{midnight, open, press, settle};
    use super::super::stargaze::{HOUR_KEY, STARGAZE_KEY};
    use super::*;
    use crate::game::level::tests::{press_hud, three_d_app_with};
    use crate::game::travel::HudAction;
    use crate::game::GameWorld;
    use crate::render::stargaze_page::{AkstadaPanel, StarName};
    use varif_core::SkyState;

    const SIZE: UVec2 = UVec2::new(640, 360);

    /// Looking up at midnight, with the chart showing.
    fn looking_up() -> App {
        let mut app = three_d_app_with(midnight(SkyState::Clear));
        press(&mut app, STARGAZE_KEY);
        settle(&mut app);
        assert!(open(&app));
        assert_eq!(app.world().resource::<Stargaze>().chart(), 1.0);
        app
    }

    fn placed(app: &App) -> Vec<Placed> {
        app.world().resource::<NightLayout>().placed.clone()
    }

    /// Turns the view so that `dir` on the celestial sphere is in the middle.
    fn look_at(app: &mut App, dir: Vec3) {
        let seen = app.world().resource::<SkyLight>().sky_turn * dir;
        let yaw = seen.x.atan2(-seen.z).to_degrees();
        let height = seen.y.asin().to_degrees();
        let mut gaze = app.world_mut().resource_mut::<Stargaze>();
        gaze.look_at(yaw, height);
        app.update();
    }

    /// A click while the mouse looks round.
    fn click(app: &mut App) {
        let world = app.world_mut();
        *world.resource_mut::<PointerMode>() = PointerMode::Look;
        world
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Left);
        world.run_system_cached(pick).unwrap();
        world.run_system_cached(open_the_akstada).unwrap();
        world.resource_mut::<ButtonInput<MouseButton>>().reset_all();
        app.update();
    }

    fn panel_shows(app: &mut App) -> bool {
        let world = app.world_mut();
        let mut panels = world.query_filtered::<&Node, With<AkstadaPanel>>();
        panels.single(world).unwrap().display != Display::None
    }

    /// The names that show.
    fn names(app: &mut App) -> Vec<String> {
        let world = app.world_mut();
        let mut names = world.query_filtered::<(&Text, &Node), With<StarName>>();
        let shown = names
            .iter(world)
            .filter(|(_, node)| node.display != Display::None);
        shown.map(|(text, _)| text.0.clone()).collect()
    }

    #[test]
    fn the_lens_goes_both_ways() {
        let rotation = Quat::from_euler(EulerRot::YXZ, 2.0, 0.7, 0.0);
        let turn = Mat3::from_rotation_y(0.4);
        let lens = SkyLens::new(rotation, turn, 60.0, SIZE, Vec2::new(0.5, -0.25));
        for at in [
            Vec2::new(320.0, 180.0),
            Vec2::new(0.0, 0.0),
            Vec2::new(600.0, 77.0),
        ] {
            let back = lens.canvas_at(lens.toward(at)).unwrap();
            assert!(back.distance(at) < 0.01, "{at} {back}");
        }
        // The view is 60 degrees across, and nothing shows from behind.
        let level = SkyLens::new(rotation, turn, 60.0, SIZE, Vec2::ZERO);
        let (left, right) = (Vec2::new(0.0, 180.0), Vec2::new(640.0, 180.0));
        let across = level.toward(left).angle_between(level.toward(right));
        assert!((across.to_degrees() - 60.0).abs() < 1e-2);
        assert_eq!(level.canvas_at(-level.toward(left)), None);
    }

    /// The middle of each constellation is its own, and the sky between them
    /// is nobody's.
    #[test]
    fn aiming_at_a_constellation_finds_it_and_the_empty_sky_finds_none() {
        let app = looking_up();
        let layout = app.world().resource::<NightLayout>();
        for (i, placed) in layout.placed.iter().enumerate() {
            assert_eq!(layout.aimed_at(placed.centre), Some(i));
            let aside = placed.centre.any_orthonormal_vector();
            let past = Quat::from_axis_angle(aside, (placed.radius + 0.1).to_radians());
            assert_ne!(layout.aimed_at(past * placed.centre), Some(i));
        }
        // The sky under the ground has none.
        let below = app.world().resource::<SkyLight>().sky_turn.transpose() * Vec3::NEG_Y;
        assert_eq!(layout.aimed_at(below), None);
    }

    #[test]
    fn a_click_picks_an_akstada_and_opens_its_panel() {
        let mut app = looking_up();
        let rig = *app.world().resource::<CameraRig>();
        let placed = placed(&app);
        for (i, major) in placed.iter().take(4).enumerate() {
            let StarSign::Major(akstada) = major.sign else {
                panic!("the Akstada come first");
            };
            look_at(&mut app, major.centre);
            assert_eq!(app.world().resource::<StarsFrame>().aimed, Some(i));
            assert!(names(&mut app).contains(&major.title));
            click(&mut app);
            let picked = app.world().resource::<StarChart>().akstada();
            assert_eq!(picked, Some(akstada));
            assert!(panel_shows(&mut app));
        }
        // A click on a minor constellation, or on nothing, closes it.
        let minor = &placed[4];
        look_at(&mut app, minor.centre);
        assert!(names(&mut app).contains(&minor.title), "{}", minor.title);
        assert!(panel_shows(&mut app), "looking away leaves it open");
        click(&mut app);
        assert!(!panel_shows(&mut app));
        look_at(&mut app, placed[0].centre);
        click(&mut app);
        assert!(panel_shows(&mut app));
        press(&mut app, STARGAZE_KEY);
        assert!(!panel_shows(&mut app));
        settle(&mut app);
        assert_eq!(names(&mut app), Vec::<String>::new());
        assert_eq!(app.world().resource::<StarsFrame>().chart, 0.0);
        assert_eq!(*app.world().resource::<CameraRig>(), rig);
    }

    /// A tap picks what is under it, wherever the view looks.
    #[test]
    fn a_tap_picks_what_is_under_it() {
        let mut app = looking_up();
        let major = placed(&app)[1].clone();
        let aside = Quat::from_axis_angle(major.centre.any_orthonormal_vector(), 0.2);
        look_at(&mut app, aside * major.centre);
        let lens = *app.world().resource::<StarChart>().lens().unwrap();
        let fit = *app.world().resource::<CanvasFit>();
        let at = in_window(&fit, lens.canvas_at(major.centre).unwrap(), 1.0);
        app.world_mut().write_message(PointerGesture::Tap { at });
        app.update();
        let picked = app.world().resource::<StarChart>().akstada();
        assert_eq!(Some(major.sign), picked.map(StarSign::Major));
        // A tap in the bars or on a button is not on the sky.
        let at = Vec2::splat(-5.0);
        app.world_mut().write_message(PointerGesture::Tap { at });
        app.update();
        assert!(app.world().resource::<StarChart>().akstada().is_some());
    }

    /// An hour goes by, and the sky comes to it by degrees and stays there.
    #[test]
    fn an_hour_passes_and_the_sky_glides_after_it() {
        for by_key in [true, false] {
            let mut app = looking_up();
            let before = app.world().resource::<SkyLight>().clone();
            if by_key {
                press(&mut app, HOUR_KEY);
            } else {
                press_hud(&mut app, HudAction::PassHour);
            }
            let world = &app.world().resource::<GameWorld>().0;
            assert_eq!((world.hour, world.minute), (1, 0));
            let mut turned = Vec::new();
            let mut last = before.sky_turn;
            for _ in 0..40 {
                app.update();
                let now = app.world().resource::<SkyLight>().sky_turn;
                turned.push((now * Vec3::X).angle_between(last * Vec3::X).to_degrees());
                last = now;
            }
            assert!(open(&app));
            assert!(turned.iter().all(|&by| by < 5.0), "{turned:?}");
            assert!(turned.iter().filter(|&&by| by > 0.1).count() > 5);
            let light = app.world().resource::<SkyLight>();
            assert_ne!(light.sky_turn, before.sky_turn);
            let there = SkyLight::at(light.time, light.latitude_mdeg, "");
            assert_eq!((light.sky_turn, light.moon), (there.sky_turn, there.moon));
        }
    }

    #[test]
    fn the_sky_and_the_moon_glide_together_and_only_while_looking_up() {
        let at = |hour, minute| {
            let date = varif_core::Date {
                year: 1,
                day_of_year: 40,
            };
            WorldTime::new(date, hour, minute)
        };
        let mut glide = SkyGlide::default();
        assert_eq!(glide.follow(at(1, 0), true, 0.1), 0.0);
        assert_eq!(glide.follow(at(2, 0), true, 0.1), 60.0);
        let half = glide.follow(at(2, 0), true, GLIDE_SECONDS / 2.0);
        assert!((half - 30.0).abs() < 1e-3, "{half}");
        // Another hour before the first is over.
        assert_eq!(glide.follow(at(3, 0), true, 0.1), half + 60.0);
        assert_eq!(glide.follow(at(3, 0), true, GLIDE_SECONDS), 0.0);
        assert_eq!(
            glide.follow(at(3, 1), true, 0.1),
            0.0,
            "a minute is no jump"
        );
        assert_eq!(glide.follow(at(4, 0), false, 0.1), 0.0);
        assert_eq!(glide.follow(at(1, 0), true, 0.1), 0.0, "another game");
        // Where the sky was an hour ago is where the clock had it then.
        let (now, then) = (
            SkyLight::at(at(2, 0), 40_000, ""),
            SkyLight::at(at(1, 0), 40_000, ""),
        );
        let behind = now.with_sky_behind(60.0);
        assert!(behind.sky_turn.abs_diff_eq(then.sky_turn, 1e-4));
        let off = behind.moon.elevation_mdeg - then.moon.elevation_mdeg;
        assert!(off.abs() < 1_000, "{off}");
    }

    /// Something that meets the party in the hour ends the look.
    #[test]
    fn an_interrupted_hour_closes_the_chart() {
        use crate::game::playback::{Beat, PlaybackQueue};
        let mut app = looking_up();
        let at = app.world().resource::<GameWorld>().0.party_at;
        press(&mut app, HOUR_KEY);
        let mut queue = app.world_mut().resource_mut::<PlaybackQueue>();
        queue.0.push([Beat::Encounter { from: at, to: at }]);
        app.update();
        assert!(!open(&app));
        settle(&mut app);
        assert_eq!(app.world().resource::<StarsFrame>().chart, 0.0);
    }

    /// With the pointer showing, a click on a constellation leaves it free.
    #[test]
    fn a_click_on_a_constellation_does_not_take_the_pointer() {
        let chart = |by_pointer, aimed| StarChart {
            by_pointer,
            aimed,
            ..default()
        };
        assert!(chart(true, Some(3)).is_pointed_at());
        assert!(!chart(true, None).is_pointed_at());
        assert!(!chart(false, Some(3)).is_pointed_at());
    }
}
