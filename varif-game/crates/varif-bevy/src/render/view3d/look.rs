//! Mouse look and the in-game cursor (asked for in the 16 Dec playtest:
//! turning only while the right button is held was close to unplayable).
//!
//! The 3D view's mouse is in one of two modes ([`PointerMode`]):
//!
//! - **Cursor.** The game draws its own pointer, a pixel-art arrow at the
//!   canvas's scale ([`GameCursor`]), in place of the system's, which is
//!   hidden over the window. It presses the HUD's buttons. Right-drag still
//!   turns the camera.
//! - **Look.** The pointer is locked to the window and hidden, and moving
//!   the mouse turns the camera with no button held ([`super::rig`]).
//!
//! A left click on the world (not on a HUD panel) goes to look, Esc comes
//! back to the cursor, and C switches either way. The view goes back to the
//! cursor by itself whenever there is nothing to look round at with the
//! mouse: the title screen, the map, a conversation, a fight, the journal,
//! an encounter card, or the window losing focus. On the web the browser lets
//! go of the pointer on its own Esc, unseen by the game; the view notices the
//! cursor moving again and follows.

use bevy::ecs::system::SystemParam;
use bevy::input::mouse::MouseButton;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};

use super::params::MouseAndKeys;
use crate::game::playback::PlaybackQueue;
use crate::game::travel::JournalOpen;
use crate::game::{GameWorld, Mode};
use crate::render::camera::CanvasFit;
use crate::render::hud::{on_panel, BlocksTaps};
use crate::render::palette::{Palette, SwatchMode};

/// The key that switches between the cursor and mouse look.
pub const SWITCH_KEY: KeyCode = KeyCode::KeyC;

/// Frames the browser is given to grant the pointer lock before a moving
/// pointer counts as let go.
pub const LOCK_GRACE_FRAMES: u32 = 10;

/// The game's own pointer, an arrow in art pixels: `#` outline, `o` fill.
/// Its tip, the top-left pixel, is the hot spot.
pub const ARROW: [&str; 13] = [
    "#.......", "##......", "#o#.....", "#oo#....", "#ooo#...", "#oooo#..", "#ooooo#.", "#oooooo#",
    "#ooo####", "#o#o#...", "##.#o#..", "#..#o#..", "....##..",
];

/// What the mouse does in the 3D view.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointerMode {
    /// The game's cursor shows and points at things.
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

/// The node that draws the game's cursor.
#[derive(Component)]
pub struct GameCursor;

/// Adds mouse look and the game's cursor to the 3D view.
pub(crate) fn build_look(app: &mut App) {
    app.init_resource::<PointerMode>()
        .add_systems(Startup, spawn_game_cursor)
        .add_systems(
            Update,
            (switch_pointer_mode, apply_pointer_mode, place_game_cursor)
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
    journal: Option<&JournalOpen>,
) -> bool {
    let in_world = mode.is_some_and(|mode| !matches!(mode.get(), Mode::Title | Mode::Editor));
    let busy = world.is_some_and(|GameWorld(world)| {
        world.conversation.is_some() || world.fight.is_some() || world.pylgrym_dead()
    }) || queue.is_some_and(|queue| queue.0.card().is_some())
        || strategy.is_some_and(|strategy| strategy.active)
        || journal.is_some_and(|journal| journal.0);
    in_world && !busy
}

/// What decides whether the mouse may look round: see [`may_look`].
#[derive(SystemParam)]
struct LookGate<'w> {
    mode: Option<Res<'w, State<Mode>>>,
    world: Option<Res<'w, GameWorld>>,
    queue: Option<Res<'w, PlaybackQueue>>,
    strategy: Option<Res<'w, super::strategy::StrategyView>>,
    journal: Option<Res<'w, JournalOpen>>,
}

impl LookGate<'_> {
    fn may_look(&self) -> bool {
        may_look(
            self.mode.as_deref(),
            self.world.as_deref(),
            self.queue.as_deref(),
            self.strategy.as_deref(),
            self.journal.as_deref(),
        )
    }
}

fn switch_pointer_mode(
    input: MouseAndKeys,
    windows: Query<(&Window, &CursorOptions), With<PrimaryWindow>>,
    panels: Query<(&ComputedNode, &UiGlobalTransform, &InheritedVisibility), With<BlocksTaps>>,
    gate: LookGate,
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
    let input = LookInput {
        click_on_world: click && !on_hud,
        escape: pressed(KeyCode::Escape),
        switch: pressed(SWITCH_KEY),
        may_look: gate.may_look(),
        lost: !window.focused || let_go || refused,
    };
    pointer.set_if_neq(next_mode(*pointer, input));
}

/// Locks and hides the system pointer while looking, and hides it in
/// favour of the game's cursor otherwise.
fn apply_pointer_mode(
    pointer: Res<PointerMode>,
    mut windows: Query<&mut CursorOptions, With<PrimaryWindow>>,
) {
    let Ok(mut options) = windows.single_mut() else {
        return;
    };
    let grab_mode = match *pointer {
        PointerMode::Cursor => CursorGrabMode::None,
        PointerMode::Look => CursorGrabMode::Locked,
    };
    if options.grab_mode != grab_mode || options.visible {
        options.grab_mode = grab_mode;
        options.visible = false;
    }
}

/// The arrow as an image: outline and fill from the palette's darkest and
/// lightest core colours, the rest clear.
pub fn arrow_image(palette: &Palette) -> Image {
    let colour = |rgb| palette.swatches[usize::from(palette.nearest(rgb, &[SwatchMode::Core]))].rgb;
    let (ink, fill) = (colour([0, 0, 0]), colour([255, 255, 255]));
    let (width, height) = (ARROW[0].len() as u32, ARROW.len() as u32);
    let data = ARROW
        .iter()
        .flat_map(|row| row.chars())
        .flat_map(|pixel| match pixel {
            '#' => [ink[0], ink[1], ink[2], 255],
            'o' => [fill[0], fill[1], fill[2], 255],
            _ => [0; 4],
        })
        .collect();
    Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        Default::default(),
    )
}

fn spawn_game_cursor(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let image = images.add(arrow_image(&Palette::bundled()));
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            display: Display::None,
            ..default()
        },
        ImageNode::new(image),
        GlobalZIndex(i32::MAX),
        GameCursor,
        Name::new("Game cursor"),
    ));
}

/// Puts the game's cursor at the pointer, one screen pixel per art pixel
/// of the canvas, and hides it while looking or with the pointer outside.
fn place_game_cursor(
    pointer: Res<PointerMode>,
    fit: Option<Res<CanvasFit>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut cursors: Query<&mut Node, With<GameCursor>>,
) {
    let Ok(window) = windows.single() else {
        return;
    };
    let at = (*pointer == PointerMode::Cursor)
        .then(|| window.cursor_position())
        .flatten();
    let art_pixel = fit.map_or(1, |fit| fit.scale) as f32 / window.scale_factor();
    for mut node in &mut cursors {
        let next = match at {
            Some(at) => Node {
                position_type: PositionType::Absolute,
                left: Val::Px(at.x),
                top: Val::Px(at.y),
                width: Val::Px(ARROW[0].len() as f32 * art_pixel),
                height: Val::Px(ARROW.len() as f32 * art_pixel),
                display: Display::Flex,
                ..default()
            },
            None => Node {
                position_type: PositionType::Absolute,
                display: Display::None,
                ..default()
            },
        };
        if *node != next {
            *node = next;
        }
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

    #[test]
    fn the_arrow_is_two_palette_colours_on_clear() {
        let palette = Palette::bundled();
        let image = arrow_image(&palette);
        let data = image.data.expect("the arrow has pixels");
        let colours: std::collections::BTreeSet<[u8; 4]> = data
            .chunks(4)
            .map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]])
            .collect();
        assert_eq!(colours.len(), 3, "outline, fill and clear");
        for colour in colours.into_iter().filter(|colour| colour[3] == 255) {
            let rgb = [colour[0], colour[1], colour[2]];
            assert!(palette.swatches.iter().any(|swatch| swatch.rgb == rgb));
        }
    }
}
