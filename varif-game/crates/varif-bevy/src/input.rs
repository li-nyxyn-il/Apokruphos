//! One pointer for mouse and touch (design, section 6): taps, drags and
//! zooms are recognised once here, so every tool is written once.
//!
//! Positions are logical window pixels, measured from the top-left, as Bevy
//! gives the cursor and touches.

use bevy::ecs::system::SystemParam;
use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
use bevy::input::touch::Touches;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};

use crate::game::travel::OpenPages;
use crate::game::GameSet;

/// How far a press may move and still be a tap, in logical pixels.
/// ASSUMPTION.
pub const TAP_SLOP: f32 = 8.0;

/// How long a press may last and still be a tap, in seconds. ASSUMPTION.
pub const TAP_TIME: f32 = 0.5;

/// How much two fingers must spread or close to zoom one step.
pub const PINCH_STEP: f32 = 1.25;

/// How far one notch of the wheel scrolls a page, in logical pixels.
/// ASSUMPTION.
pub const WHEEL_LINE: f32 = 40.0;

/// The id a button of the mouse uses as a contact.
const MOUSE: u64 = u64::MAX;

/// What the pointer did.
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub enum PointerGesture {
    /// A press and release in one spot.
    Tap { at: Vec2 },
    /// The same with the mouse's right button.
    RightTap { at: Vec2 },
    /// A press moved by `by` since the last frame.
    Drag { by: Vec2 },
    /// A zoom step, closer or further out, about a point.
    Zoom { closer: bool, at: Vec2 },
}

/// What the pointer did on a page: the journal or the packs. An open page has the
/// whole pointer: these are sent in place of [`PointerGesture`]s, so nothing
/// behind it is tapped, dragged or zoomed.
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub enum PageGesture {
    /// A press and release in one spot.
    Tap { at: Vec2 },
    /// A drag or the wheel moved the page: `by` logical pixels further down.
    Scroll { by: f32 },
}

impl PageGesture {
    /// What `gesture` does on a page. Zooming does nothing there.
    fn of(gesture: PointerGesture) -> Option<PageGesture> {
        match gesture {
            PointerGesture::Tap { at } => Some(PageGesture::Tap { at }),
            PointerGesture::Drag { by } => Some(PageGesture::Scroll { by: -by.y }),
            PointerGesture::RightTap { .. } | PointerGesture::Zoom { .. } => None,
        }
    }
}

/// Screen boxes, in logical pixels, that hold UI of their own (the dev
/// menu): a press inside one is theirs, not the game's. `busy` hands the
/// whole pointer over, as while a slider there is dragged.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct PointerShields {
    pub rects: Vec<Rect>,
    pub busy: bool,
}

/// Where the pointer is, and whether it is pressed.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct Pointer {
    pub at: Option<Vec2>,
    pub pressed: bool,
}

/// Turns each frame's contacts (the pressed mouse button, or the touches)
/// into gestures.
#[derive(Clone, Debug, Default)]
pub struct GestureTracker {
    /// Each contact's position last frame.
    last: Vec<(u64, Vec2)>,
    /// Where and when the gesture began.
    start: Option<(Vec2, f32)>,
    /// Moved past the tap slop.
    moved: bool,
    /// Had two contacts or more at some point.
    many: bool,
    /// The spread of two fingers at the last zoom step.
    pinch: Option<f32>,
}

impl GestureTracker {
    /// The gestures made by this frame's contacts, at `now` seconds.
    pub fn update(&mut self, contacts: &[(u64, Vec2)], now: f32) -> Vec<PointerGesture> {
        let mut gestures = Vec::new();
        if let (None, Some((_, first))) = (self.start, contacts.first()) {
            self.start = Some((*first, now));
        }
        match contacts {
            [] => {
                if let (Some((_, began)), Some(&(_, last))) = (self.start, self.last.first()) {
                    if !self.moved && !self.many && now - began <= TAP_TIME {
                        gestures.push(PointerGesture::Tap { at: last });
                    }
                }
                *self = Self::default();
                return gestures;
            }
            [(_, a), (_, b), ..] => {
                self.many = true;
                let spread = a.distance(*b);
                let base = *self.pinch.get_or_insert(spread);
                if base > 0.0 && (spread / base >= PINCH_STEP || base / spread >= PINCH_STEP) {
                    gestures.push(PointerGesture::Zoom {
                        closer: spread > base,
                        at: (*a + *b) / 2.0,
                    });
                    self.pinch = Some(spread);
                }
            }
            [(id, at)] => {
                self.pinch = None;
                if !self.many {
                    let start = self.start.map_or(*at, |(start, _)| start);
                    if at.distance(start) > TAP_SLOP {
                        self.moved = true;
                    }
                    let before = self.last.iter().find(|(last, _)| last == id);
                    if let (true, Some((_, before))) = (self.moved, before) {
                        if at != before {
                            gestures.push(PointerGesture::Drag { by: *at - *before });
                        }
                    }
                }
            }
        }
        self.last = contacts.to_vec();
        gestures
    }
}

/// Reads the mouse, the touches and the wheel into [`Pointer`] and
/// [`PointerGesture`]s.
pub struct PointerPlugin;

impl Plugin for PointerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Pointer>()
            .init_resource::<PointerShields>()
            .add_message::<PointerGesture>()
            .add_message::<PageGesture>()
            .add_systems(Update, read_pointer.in_set(GameSet::Input));
    }
}

/// The raw pointer this frame: the window's cursor, the mouse buttons,
/// the touches and the wheel.
#[derive(SystemParam)]
pub(crate) struct RawPointer<'w, 's> {
    windows: Query<'w, 's, (&'static Window, Option<&'static CursorOptions>), With<PrimaryWindow>>,
    buttons: Option<Res<'w, ButtonInput<MouseButton>>>,
    touches: Option<Res<'w, Touches>>,
    wheel: MessageReader<'w, 's, MouseWheel>,
}

/// Whether a page such as the journal is open, and where its gestures go
/// when one is.
#[derive(SystemParam)]
pub(crate) struct PagePointer<'w> {
    open: OpenPages<'w>,
    gestures: MessageWriter<'w, PageGesture>,
}

pub(crate) fn read_pointer(
    raw: RawPointer,
    time: Res<Time>,
    (mut tracker, mut right): (Local<GestureTracker>, Local<GestureTracker>),
    mut pointer: ResMut<Pointer>,
    mut gestures: MessageWriter<PointerGesture>,
    shields: Option<Res<PointerShields>>,
    page_pointer: PagePointer,
) {
    let RawPointer {
        windows,
        buttons,
        touches,
        mut wheel,
    } = raw;
    let PagePointer {
        open: pages,
        gestures: mut page_gestures,
    } = page_pointer;
    // A locked pointer (mouse look in the 3D view) points at nothing and
    // presses nothing.
    let cursor = windows
        .single()
        .ok()
        .filter(|(_, options)| {
            options.is_none_or(|options| options.grab_mode == CursorGrabMode::None)
        })
        .and_then(|(window, _)| window.cursor_position());
    // A press counts for the frame it began in even if it has already ended:
    // a quick click or tap can start and end between two frames.
    let mut contacts: Vec<(u64, Vec2)> = Vec::new();
    if let Some(touches) = &touches {
        let pressed = touches.iter().chain(
            touches
                .iter_just_pressed()
                .filter(|touch| touches.get_pressed(touch.id()).is_none()),
        );
        contacts.extend(pressed.map(|touch| (touch.id(), touch.position())));
    }
    let mouse_down = |button| {
        let buttons = buttons.as_ref();
        buttons.is_some_and(|buttons| buttons.pressed(button) || buttons.just_pressed(button))
    };
    let of_right = cursor.filter(|_| mouse_down(MouseButton::Right));
    let of_right: Vec<(u64, Vec2)> = of_right.map(|at| (MOUSE, at)).into_iter().collect();
    if contacts.is_empty() && mouse_down(MouseButton::Left) {
        contacts.extend(cursor.map(|at| (MOUSE, at)));
    }

    // A press on a shielded box, or a cursor over one, is not the game's:
    // the gesture so far is dropped, so no tap lands behind the box.
    let shielded = shields.is_some_and(|shields| {
        shields.busy
            || contacts
                .iter()
                .map(|(_, at)| *at)
                .chain(cursor)
                .any(|at| shields.rects.iter().any(|rect| rect.contains(at)))
    });
    if shielded {
        *tracker = GestureTracker::default();
        *right = GestureTracker::default();
        pointer.set_if_neq(Pointer::default());
        wheel.clear();
        return;
    }

    pointer.set_if_neq(Pointer {
        at: contacts.first().map(|(_, at)| *at).or(cursor),
        pressed: !contacts.is_empty(),
    });
    let made = tracker.update(&contacts, time.elapsed_secs());
    let made_right = right.update(&of_right, time.elapsed_secs());
    if pages.any() {
        page_gestures.write_batch(made.into_iter().filter_map(PageGesture::of));
        let down: f32 = wheel
            .read()
            .map(|scroll| match scroll.unit {
                MouseScrollUnit::Line => -scroll.y * WHEEL_LINE,
                MouseScrollUnit::Pixel => -scroll.y,
            })
            .sum();
        if down != 0.0 {
            page_gestures.write(PageGesture::Scroll { by: down });
        }
        return;
    }
    gestures.write_batch(made);
    // A drag of the right button is the camera's.
    gestures.write_batch(made_right.into_iter().filter_map(|gesture| match gesture {
        PointerGesture::Tap { at } => Some(PointerGesture::RightTap { at }),
        _ => None,
    }));

    let scrolled: f32 = wheel.read().map(|scroll| scroll.y).sum();
    if scrolled != 0.0 {
        if let Some(at) = cursor {
            gestures.write(PointerGesture::Zoom {
                closer: scrolled > 0.0,
                at,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u64 = 1;
    const B: u64 = 2;

    fn at(x: f32, y: f32) -> Vec2 {
        Vec2::new(x, y)
    }

    /// Feeds frames of contacts one tenth of a second apart and collects
    /// every gesture.
    fn play(frames: &[&[(u64, Vec2)]]) -> Vec<PointerGesture> {
        let mut tracker = GestureTracker::default();
        frames
            .iter()
            .enumerate()
            .flat_map(|(index, contacts)| tracker.update(contacts, index as f32 * 0.1))
            .collect()
    }

    /// What each run of contacts makes: a press and release in one spot is
    /// a tap; held too long it is nothing; moving past the slop drags and
    /// does not tap; spreading two fingers zooms closer and pinching zooms
    /// out; and a second finger turns a tap into nothing.
    #[test]
    fn contacts_make_taps_drags_and_zooms() {
        let held: &[(u64, Vec2)] = &[(A, at(10.0, 10.0))];
        let mut held_too_long = vec![held; 7];
        held_too_long.push(&[]);
        type Frames<'a> = &'a [&'a [(u64, Vec2)]];
        let cases: [(&str, Frames, Vec<PointerGesture>); 5] = [
            (
                "a press and release in one spot",
                &[&[(A, at(10.0, 10.0))], &[(A, at(12.0, 11.0))], &[]],
                vec![PointerGesture::Tap { at: at(12.0, 11.0) }],
            ),
            ("a press held too long", &held_too_long, vec![]),
            (
                "moving past the slop",
                &[
                    &[(A, at(10.0, 10.0))],
                    &[(A, at(14.0, 10.0))],
                    &[(A, at(30.0, 15.0))],
                    &[(A, at(35.0, 15.0))],
                    &[],
                ],
                vec![
                    PointerGesture::Drag { by: at(16.0, 5.0) },
                    PointerGesture::Drag { by: at(5.0, 0.0) },
                ],
            ),
            (
                "spreading then pinching two fingers",
                &[
                    &[(A, at(100.0, 100.0)), (B, at(200.0, 100.0))],
                    &[(A, at(90.0, 100.0)), (B, at(210.0, 100.0))],
                    &[(A, at(80.0, 100.0)), (B, at(220.0, 100.0))],
                    &[(A, at(130.0, 100.0)), (B, at(170.0, 100.0))],
                    &[],
                ],
                vec![
                    PointerGesture::Zoom {
                        closer: true,
                        at: at(150.0, 100.0),
                    },
                    PointerGesture::Zoom {
                        closer: false,
                        at: at(150.0, 100.0),
                    },
                ],
            ),
            (
                "a second finger during a tap",
                &[
                    &[(A, at(10.0, 10.0))],
                    &[(A, at(10.0, 10.0)), (B, at(50.0, 10.0))],
                    &[(A, at(10.0, 10.0))],
                    &[],
                ],
                vec![],
            ),
        ];
        for (name, frames, wanted) in cases {
            assert_eq!(play(frames), wanted, "{name}");
        }
    }
}

#[cfg(test)]
mod plugin_tests {
    use super::*;
    use bevy::math::DVec2;

    /// A headless app with the pointer plugin and the cursor at (300, 200).
    fn mouse_app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, PointerPlugin))
            .init_resource::<ButtonInput<MouseButton>>()
            .add_message::<MouseWheel>();
        let mut window = Window::default();
        window.set_physical_cursor_position(Some(DVec2::new(300.0, 200.0)));
        app.world_mut().spawn((window, PrimaryWindow));
        app.update();
        app
    }

    fn gestures(app: &App) -> Vec<PointerGesture> {
        let messages = app.world().resource::<Messages<PointerGesture>>();
        messages.get_cursor().read(messages).copied().collect()
    }

    /// A mouse click is a tap where the cursor is, even one quicker than a
    /// frame.
    #[test]
    fn a_mouse_click_is_a_tap_where_the_cursor_is() {
        let tap = vec![PointerGesture::Tap {
            at: Vec2::new(300.0, 200.0),
        }];
        let mut app = mouse_app();
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Left);
        app.update();
        assert_eq!(
            *app.world().resource::<Pointer>(),
            Pointer {
                at: Some(Vec2::new(300.0, 200.0)),
                pressed: true
            }
        );

        // Bevy's input plugin clears the edges each frame; this app has none.
        let mut buttons = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
        buttons.clear();
        buttons.release(MouseButton::Left);
        app.update();
        assert_eq!(gestures(&app), tap);

        // Both edges arrive between two frames, as a browser's quick click
        // can.
        let mut app = mouse_app();
        let mut buttons = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
        buttons.press(MouseButton::Left);
        buttons.release(MouseButton::Left);
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .clear();
        app.update();
        assert_eq!(gestures(&app), tap, "a click quicker than a frame");

        // A click on a shielded box (the dev menu) is the box's, not a tap.
        let mut app = mouse_app();
        app.world_mut().resource_mut::<PointerShields>().rects =
            vec![Rect::new(250.0, 150.0, 350.0, 250.0)];
        let mut buttons = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
        buttons.press(MouseButton::Left);
        buttons.release(MouseButton::Left);
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .clear();
        app.update();
        assert!(gestures(&app).is_empty(), "a click on the dev menu");
        assert_eq!(*app.world().resource::<Pointer>(), Pointer::default());
    }

    #[test]
    fn lifting_one_finger_after_a_pinch_does_not_drag() {
        let mut tracker = GestureTracker::default();
        assert!(tracker
            .update(
                &[(1, Vec2::new(100.0, 100.0)), (2, Vec2::new(200.0, 100.0))],
                0.0
            )
            .is_empty());
        let zoom = tracker.update(
            &[(1, Vec2::new(80.0, 100.0)), (2, Vec2::new(220.0, 100.0))],
            0.1,
        );
        assert!(matches!(zoom.as_slice(), [PointerGesture::Zoom { .. }]));
        // Lift the second finger while the first moves slightly: should NOT
        // jump into a single-finger drag before all fingers are released.
        assert!(tracker
            .update(&[(1, Vec2::new(80.0, 100.0))], 0.12)
            .is_empty());
        assert!(tracker
            .update(&[(1, Vec2::new(120.0, 100.0))], 0.14)
            .is_empty());
        assert!(tracker.update(&[], 0.16).is_empty());
    }
}
