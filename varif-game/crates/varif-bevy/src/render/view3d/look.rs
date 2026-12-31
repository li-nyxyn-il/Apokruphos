//! Mouse look (asked for in the 16 Dec playtest:
//! turning only while the right button is held was close to unplayable).
//!
//! The 3D view's mouse is in one of two modes ([`PointerMode`]):
//!
//! - **Cursor.** The quill ([`crate::render::cursor`]) shows and presses the
//!   HUD's buttons. Right-drag still turns the camera.
//! - **Look.** The pointer is locked to the window and hidden, and moving
//!   the mouse turns the camera with no button held ([`super::rig`]).
//!
//! A left click on the world (not on a HUD panel) goes to look, Esc comes
//! back to the cursor, and C switches either way. The view goes back to the
//! cursor by itself whenever there is nothing to look round at with the
//! mouse: the title screen, the map, a conversation, a fight by rounds, the journal, the packs,
//! an encounter card, the look for a point to mark ([`super::sighting`]), or the window losing focus. On the web the browser lets
//! go of the pointer on its own Esc, unseen by the game; the view notices the
//! cursor moving again and follows.

use bevy::ecs::system::SystemParam;
use bevy::input::mouse::MouseButton;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};

use super::params::MouseAndKeys;
use super::star_chart::StarChart;
use super::stargaze::Stargaze;
use crate::game::playback::PlaybackQueue;
use crate::game::skirmish::{is_live, Skirmish};
use crate::game::travel::OpenPages;
use crate::game::{GameWorld, Mode};
use crate::render::hud::{on_panel, BlocksTaps};

/// The key that switches between the cursor and mouse look.
pub const SWITCH_KEY: KeyCode = KeyCode::KeyC;

/// Frames the browser is given to grant the pointer lock before a moving
/// pointer counts as let go.
pub const LOCK_GRACE_FRAMES: u32 = 10;

/// What the mouse does in the 3D view.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointerMode {
    /// The quill shows and points at things.
    #[default]
    Cursor,
    /// The pointer is locked and moving the mouse turns the camera.
    Look,
}

/// One frame's reasons to change [`PointerMode`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LookInput {
    /// The left button went down on the world, not on a HUD panel.
    pub click_on_world: bool,
    pub escape: bool,
    /// [`SWITCH_KEY`] went down.
    pub switch: bool,
    /// The view has something to look round at with the mouse.
    pub may_look: bool,
    /// The pointer got away from the lock (the window lost focus, or the
    /// browser let go of it).
    pub lost: bool,
}

/// The mode after `input`.
pub fn next_mode(mode: PointerMode, input: LookInput) -> PointerMode {
    if !input.may_look || input.lost {
        return PointerMode::Cursor;
    }
    match mode {
        PointerMode::Cursor if input.click_on_world || input.switch => PointerMode::Look,
        PointerMode::Look if input.escape || input.switch => PointerMode::Cursor,
        mode => mode,
    }
}

/// Adds mouse look to the 3D view.
pub(crate) fn build_look(app: &mut App) {
    app.init_resource::<PointerMode>().add_systems(
        Update,
        (switch_pointer_mode, apply_pointer_mode)
            .chain()
            // The click that locks the pointer is read as a press first.
            .after(crate::input::read_pointer)
            .before(crate::game::GameSet::Presentation),
    );
}

/// Whether the mouse may look round now: in the world, with nothing open
/// that takes the mouse.
fn may_look(
    mode: Option<&State<Mode>>,
    world: Option<&GameWorld>,
    queue: Option<&PlaybackQueue>,
    strategy: Option<&super::strategy::StrategyView>,
    page_open: bool,
) -> bool {
    let in_world = mode.is_some_and(|mode| !matches!(mode.get(), Mode::Title | Mode::Editor));
    let busy = world.is_some_and(|GameWorld(world)| {
        let by_rounds = world.fight.is_some() && !is_live(world);
        world.conversation.is_some() || by_rounds || world.pylgrym_dead()
    }) || queue.is_some_and(|queue| queue.0.card().is_some())
        || strategy.is_some_and(|strategy| strategy.open())
        || page_open;
    in_world && !busy
}

/// What decides whether the mouse may look round: see [`may_look`].
#[derive(SystemParam)]
pub(crate) struct LookGate<'w> {
    mode: Option<Res<'w, State<Mode>>>,
    world: Option<Res<'w, GameWorld>>,
    queue: Option<Res<'w, PlaybackQueue>>,
    strategy: Option<Res<'w, super::strategy::StrategyView>>,
    pages: OpenPages<'w>,
    sighting: Option<Res<'w, crate::game::travel::Sighting>>,
}

impl LookGate<'_> {
    /// Whether the player may talk to someone, use something at hand or
    /// watch the stars: as [`LookGate::may_look`], and with no fight on.
    pub fn may_reach(&self) -> bool {
        self.may_look()
            && self
                .world
                .as_ref()
                .is_none_or(|world| world.0.fight.is_none())
    }

    pub fn may_look(&self) -> bool {
        // The player points at what they mark.
        !self.sighting.as_ref().is_some_and(|sighting| sighting.0)
            && may_look(
                self.mode.as_deref(),
                self.world.as_deref(),
                self.queue.as_deref(),
                self.strategy.as_deref(),
                self.pages.any(),
            )
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn switch_pointer_mode(
    input: MouseAndKeys,
    windows: Query<(&Window, &CursorOptions), With<PrimaryWindow>>,
    panels: Query<(&ComputedNode, &UiGlobalTransform, &InheritedVisibility), With<BlocksTaps>>,
    gate: LookGate,
    (gaze, chart): (Option<Res<Stargaze>>, Option<Res<StarChart>>),
    skirmish: Option<Res<Skirmish>>,
    mut held: Local<(u32, Option<Vec2>)>,
    mut pointer: ResMut<PointerMode>,
) {
    let MouseAndKeys { keys, buttons, .. } = input;
    let Ok((window, options)) = windows.single() else {
        return;
    };
    let cursor = window.cursor_position();
    let pressed = |key| keys.as_ref().is_some_and(|keys| keys.just_pressed(key));
    let click = buttons
        .as_ref()
        .is_some_and(|buttons| buttons.just_pressed(MouseButton::Left));
    let on_hud = cursor.is_some_and(|at| on_panel(&panels, at * window.scale_factor()));
    // Frames spent looking, and where the pointer stood last frame. A
    // locked pointer stands still on the web, so once the browser has had a
    // few frames to grant the lock, one that moves has been let go.
    // Natively the lock may fall back to confining the pointer, which still
    // moves, so there only focus counts.
    let looking = *pointer == PointerMode::Look;
    let (frames, last) = *held;
    let let_go = cfg!(target_arch = "wasm32")
        && looking
        && frames > LOCK_GRACE_FRAMES
        && cursor.is_some()
        && cursor != last;
    *held = if looking {
        (frames.saturating_add(1), cursor)
    } else {
        (0, None)
    };
    // The window refused the lock and put the pointer back.
    let refused = looking && frames > 0 && options.grab_mode == CursorGrabMode::None;
    // On the star chart, a click on a constellation picks it.
    let on_figure = chart.is_some_and(|chart| chart.is_pointed_at());
    // In a paused fight it picks someone to follow.
    let paused = skirmish.is_some_and(|skirmish| skirmish.paused);
    let input = LookInput {
        click_on_world: click && !on_hud && !on_figure && !paused,
        // Esc ends a look at the stars first ([`super::stargaze`]).
        escape: pressed(KeyCode::Escape) && !gaze.is_some_and(|gaze| gaze.is_open()),
        switch: pressed(SWITCH_KEY),
        may_look: gate.may_look(),
        lost: !window.focused || let_go || refused,
    };
    pointer.set_if_neq(next_mode(*pointer, input));
}

/// Locks and hides the pointer while looking, and shows it otherwise.
fn apply_pointer_mode(
    pointer: Res<PointerMode>,
    mut windows: Query<&mut CursorOptions, With<PrimaryWindow>>,
) {
    let Ok(mut options) = windows.single_mut() else {
        return;
    };
    let (grab_mode, visible) = match *pointer {
        PointerMode::Cursor => (CursorGrabMode::None, true),
        PointerMode::Look => (CursorGrabMode::Locked, false),
    };
    if options.grab_mode != grab_mode || options.visible != visible {
        options.grab_mode = grab_mode;
        options.visible = visible;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_or_c_looks_and_esc_or_c_brings_the_cursor_back() {
        use PointerMode::{Cursor, Look};
        let open = LookInput {
            may_look: true,
            ..default()
        };
        let click = LookInput {
            click_on_world: true,
            ..open
        };
        let escape = LookInput {
            escape: true,
            ..open
        };
        let switch = LookInput {
            switch: true,
            ..open
        };
        assert_eq!(next_mode(Cursor, click), Look);
        assert_eq!(next_mode(Cursor, switch), Look);
        assert_eq!(next_mode(Cursor, escape), Cursor);
        assert_eq!(next_mode(Look, escape), Cursor);
        assert_eq!(next_mode(Look, switch), Cursor);
        assert_eq!(next_mode(Look, click), Look);
        // The map, a conversation or a lost lock always hand the cursor back.
        assert_eq!(
            next_mode(
                Look,
                LookInput {
                    may_look: false,
                    ..click
                }
            ),
            Cursor
        );
        assert_eq!(next_mode(Look, LookInput { lost: true, ..open }), Cursor);
    }

    #[test]
    fn looking_turns_the_camera_with_no_button_held() {
        use super::super::rig::{steer_rig, CameraRig};
        use bevy::input::mouse::AccumulatedMouseMotion;
        let yaw_after = |mode| {
            let mut app = App::new();
            app.add_plugins(MinimalPlugins)
                .init_resource::<CameraRig>()
                .insert_resource(AccumulatedMouseMotion {
                    delta: Vec2::new(100.0, 0.0),
                })
                .insert_resource(mode)
                .add_systems(Update, steer_rig);
            app.update();
            app.world().resource::<CameraRig>().yaw
        };
        assert_eq!(yaw_after(PointerMode::Cursor), CameraRig::default().yaw);
        assert_ne!(yaw_after(PointerMode::Look), CameraRig::default().yaw);
    }
}
